use std::{
    collections::HashMap,
    io,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    sync::Arc,
    time::Duration,
};

use anyhow::Result;
use socks5_impl::{
    protocol::{
        Address, AsyncStreamOperation, AuthMethod, Command, Reply, Request, Response, handshake,
    },
    server::AssociatedUdpSocket,
};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt},
    net::{TcpListener, TcpStream, UdpSocket, lookup_host},
    sync::Semaphore,
    time::{Instant, sleep, timeout},
};

use crate::capture::{Capture, Direction, Kind};

pub async fn serve(
    listener: TcpListener,
    device: Option<IpAddr>,
    advertised: Option<Ipv4Addr>,
    capture: Capture,
) -> Result<()> {
    let sessions = Arc::new(Semaphore::new(512));
    loop {
        let (stream, peer) = listener.accept().await?;
        if device.is_some_and(|device| device != peer.ip()) {
            continue;
        }
        let Ok(permit) = sessions.clone().try_acquire_owned() else {
            continue;
        };
        let capture = capture.clone();
        tokio::spawn(async move {
            let _permit = permit;
            let _ = handle(stream, peer, advertised, capture).await;
        });
    }
}

async fn handshake(stream: &mut TcpStream) -> Result<Request> {
    let request = handshake::Request::retrieve_from_async_stream(stream).await?;
    if !request.evaluate_method(AuthMethod::NoAuth) {
        handshake::Response::new(AuthMethod::NoAcceptableMethods)
            .write_to_async_stream(stream)
            .await?;
        anyhow::bail!("SOCKS authentication method unavailable");
    }
    handshake::Response::new(AuthMethod::NoAuth)
        .write_to_async_stream(stream)
        .await?;
    Ok(Request::retrieve_from_async_stream(stream).await?)
}

async fn handle(
    mut stream: TcpStream,
    peer: SocketAddr,
    advertised: Option<Ipv4Addr>,
    capture: Capture,
) -> Result<()> {
    let request = timeout(Duration::from_secs(8), handshake(&mut stream)).await??;
    match request.command {
        Command::Connect => tcp(stream, request.address, peer, capture).await,
        Command::UdpAssociate => udp(stream, peer, advertised, capture).await,
        _ => {
            reply(
                &mut stream,
                Reply::CommandNotSupported,
                Address::unspecified(),
            )
            .await
        }
    }
}

async fn reply(stream: &mut TcpStream, status: Reply, address: Address) -> Result<()> {
    Response::new(status, address)
        .write_to_async_stream(stream)
        .await?;
    Ok(())
}

async fn tcp(
    mut stream: TcpStream,
    destination: Address,
    peer: SocketAddr,
    capture: Capture,
) -> Result<()> {
    let id = capture.start(
        Kind::Tcp,
        "TCP",
        &destination.to_string(),
        &peer.to_string(),
        "SOCKS5",
    );
    let result = async {
        let connect = async {
            match &destination {
                Address::DomainAddress(host, port) => {
                    TcpStream::connect((host.as_ref(), *port)).await
                }
                Address::SocketAddress(address) => TcpStream::connect(address).await,
            }
        };
        let mut target = match timeout(Duration::from_secs(10), connect).await {
            Ok(Ok(socket)) => socket,
            error => {
                reply(&mut stream, Reply::HostUnreachable, Address::unspecified()).await?;
                anyhow::bail!(
                    "{}",
                    error
                        .map(|r| r.unwrap_err().to_string())
                        .unwrap_or_else(|e| e.to_string())
                );
            }
        };
        reply(&mut stream, Reply::Succeeded, target.local_addr()?.into()).await?;
        capture.state(id, "Open");
        let (from_client, to_client) = stream.split();
        let (from_target, to_target) = target.split();

        tokio::try_join!(
            relay(from_client, to_target, &capture, id, Direction::Outgoing),
            relay(from_target, to_client, &capture, id, Direction::Incoming),
        )?;
        Ok::<(), anyhow::Error>(())
    }
    .await;

    match &result {
        Ok(()) => capture.finish(id, "Closed", None),
        Err(error) => capture.finish(id, "Failed", Some(error.to_string())),
    }
    result
}

async fn relay(
    mut source: impl AsyncRead + Unpin,
    mut target: impl AsyncWrite + Unpin,
    capture: &Capture,
    id: u64,
    direction: Direction,
) -> io::Result<()> {
    let mut buffer = [0; 8192];
    loop {
        let read = source.read(&mut buffer).await?;
        if read == 0 {
            return target.shutdown().await;
        }
        target.write_all(&buffer[..read]).await?;
        capture.bytes(id, direction, &buffer[..read]);
    }
}

async fn resolve(address: Address) -> Option<SocketAddr> {
    match address {
        Address::SocketAddress(address) => Some(address),
        Address::DomainAddress(host, port) => {
            timeout(Duration::from_secs(4), lookup_host((host.as_ref(), port)))
                .await
                .ok()?
                .ok()?
                .next()
        }
    }
}

async fn udp(
    mut stream: TcpStream,
    peer: SocketAddr,
    advertised: Option<Ipv4Addr>,
    capture: Capture,
) -> Result<()> {
    let local = UdpSocket::bind((stream.local_addr()?.ip(), 0)).await?;
    let mut relay_address = local.local_addr()?;
    if let Some(ip) = advertised {
        relay_address.set_ip(ip.into());
    }
    let relay = AssociatedUdpSocket::from((local, 65_507));
    let v4 = UdpSocket::bind((Ipv4Addr::UNSPECIFIED, 0)).await?;
    let v6 = UdpSocket::bind((Ipv6Addr::UNSPECIFIED, 0)).await.ok();
    reply(&mut stream, Reply::Succeeded, relay_address.into()).await?;

    let mut client = None;
    let mut flows = HashMap::<SocketAddr, u64>::new();
    let mut v4_buffer = vec![0; 65_507];
    let mut v6_buffer = vec![0; 65_507];
    let inactivity = sleep(Duration::from_secs(120));
    tokio::pin!(inactivity);

    let result = async {
        loop {
            let (len, remote, buffer) = tokio::select! {
                _ = stream.read_u8() => break,
                _ = &mut inactivity => break,
                packet = relay.recv_from() => {
                    let Ok((packet, fragment, destination, source)) = packet else { continue };
                    if fragment != 0 || source.ip() != peer.ip() || client.is_some_and(|client| client != source) {
                        continue;
                    }
                    client = Some(source);
                    let label = destination.to_string();
                    let Some(destination) = resolve(destination).await else { continue };
                    if flows.len() >= 64 && !flows.contains_key(&destination) {
                        continue;
                    }
                    let socket = if destination.is_ipv4() { &v4 }
                        else if let Some(socket) = &v6 { socket } else { continue };
                    let id = *flows.entry(destination).or_insert_with(|| {
                        let id = capture.start(Kind::Udp, "UDP", &label, &peer.to_string(), "SOCKS5");
                        capture.state(id, "Open");
                        id
                    });
                    if socket.send_to(&packet, destination).await.is_ok() {
                        capture.message(id, Direction::Outgoing, "Datagram", &packet);
                    }
                    inactivity.as_mut().reset(Instant::now() + Duration::from_secs(120));
                    continue;
                }
                data = v4.recv_from(&mut v4_buffer) => {
                    let (len, remote) = data?;
                    (len, remote, &v4_buffer)
                }
                data = async {
                    match &v6 {
                        Some(socket) => socket.recv_from(&mut v6_buffer).await,
                        None => std::future::pending().await,
                    }
                } => {
                    let (len, remote) = data?;
                    (len, remote, &v6_buffer)
                }
            };
            if let (Some(client), Some(id)) = (client, flows.get(&remote)) {
                let packet = &buffer[..len];
                relay.send_to(packet, 0, remote.into(), client).await?;
                capture.message(*id, Direction::Incoming, "Datagram", packet);
                inactivity.as_mut().reset(Instant::now() + Duration::from_secs(120));
            }
        }
        Ok::<(), anyhow::Error>(())
    }.await;
    for id in flows.into_values() {
        match &result {
            Ok(()) => capture.finish(id, "Closed", None),
            Err(error) => capture.finish(id, "Failed", Some(error.to_string())),
        }
    }
    result
}
