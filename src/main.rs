mod authority;
mod capture;
mod http_proxy;
mod socks;
mod viewer;

use std::{
    net::{IpAddr, Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
};

use anyhow::{Context, Result, ensure};
use clap::Parser;
use hudsucker::{
    Proxy,
    certificate_authority::RcgenAuthority,
    rustls::{ClientConfig, RootCertStore, crypto::aws_lc_rs},
};
use tokio::net::TcpListener;

use capture::Capture;
use http_proxy::Inspector;

#[derive(Parser)]
#[command(
    version,
    about = "Inspect mobile HTTP, WebSocket and socket traffic locally"
)]
struct Options {
    /// Advertise the Android Emulator host alias for UDP relay.
    #[arg(long, conflicts_with = "lan")]
    emulator: bool,
    /// Local Wi-Fi IPv4 address to bind the proxies to. Defaults to loopback.
    #[arg(long, requires = "device")]
    lan: Option<Ipv4Addr>,
    /// Wi-Fi IP of the phone permitted to connect on the LAN.
    #[arg(long, requires = "lan")]
    device: Option<IpAddr>,
    #[arg(long, default_value_t = 8080)]
    http_port: u16,
    #[arg(long, default_value_t = 1080)]
    socks_port: u16,
    #[arg(long, default_value_t = 8787)]
    ui_port: u16,
    /// Hostname to leave encrypted when it uses HTTP CONNECT. Repeat per host.
    #[arg(long)]
    pass_through: Vec<String>,
    #[arg(long, default_value = ".traffic-lens")]
    data_dir: PathBuf,
    /// Open the local inspector in the default browser.
    #[arg(long)]
    open: bool,
}

#[tokio::main]
async fn main() -> Result<()> {
    let options = Options::parse();
    let bind_ip = options.lan.unwrap_or(Ipv4Addr::LOCALHOST);
    ensure!(
        !bind_ip.is_unspecified() && !bind_ip.is_multicast() && !bind_ip.is_broadcast(),
        "Supply the Mac's concrete Wi-Fi address"
    );
    let http = TcpListener::bind((bind_ip, options.http_port))
        .await
        .context("bind HTTP proxy")?;
    let socks = TcpListener::bind((bind_ip, options.socks_port))
        .await
        .context("bind SOCKS proxy")?;
    let ui = TcpListener::bind((Ipv4Addr::LOCALHOST, options.ui_port))
        .await
        .context("bind inspector")?;
    let http_address = http.local_addr()?;
    let socks_address = socks.local_addr()?;
    let ui_address: SocketAddr = ui.local_addr()?;

    let (issuer, cert) = authority::load(&options.data_dir).context("load local debug CA")?;
    let cert = Arc::new(cert);
    let provider = aws_lc_rs::default_provider();
    let roots = RootCertStore::from_iter(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    let tls = ClientConfig::builder_with_provider(Arc::new(provider.clone()))
        .with_safe_default_protocol_versions()?
        .with_root_certificates(roots)
        .with_no_client_auth();
    let capture = Capture::default();
    let handler = Inspector::new(
        capture.clone(),
        options.device,
        cert.clone(),
        Arc::new(tls),
        options.pass_through,
    );
    let proxy = Proxy::builder()
        .with_listener(http)
        .with_ca(RcgenAuthority::new(issuer, 512, provider.clone()))
        .with_rustls_connector(provider)
        .with_http_handler(handler)
        .build()?;

    let viewer = viewer::Viewer::new(
        capture.clone(),
        cert,
        http_address,
        socks_address,
        ui_address,
        options.device,
    )?;
    let url = viewer.url();
    let app = viewer.router();

    println!("Inspector  {url}");
    println!("HTTP proxy {http_address}");
    println!("SOCKS5     {socks_address}");
    println!(
        "Debug CA   {}",
        options.data_dir.join("traffic-lens-ca.cer").display()
    );
    if let Some(device) = options.device {
        println!("Device     {device}");
    }
    if options.open {
        open_browser(&url);
    }

    tokio::select! {
        result = proxy.start() => result.context("HTTP proxy stopped"),
        result = socks::serve(socks, options.device, options.emulator.then_some(Ipv4Addr::new(10, 0, 2, 2)), capture) => result.context("SOCKS proxy stopped"),
        result = axum::serve(ui, app) => result.context("inspector stopped"),
        signal = tokio::signal::ctrl_c() => signal.context("handle terminal interrupt"),
    }
}

fn open_browser(url: &str) {
    #[cfg(target_os = "macos")]
    let command = ("open", vec![url]);
    #[cfg(target_os = "windows")]
    let command = ("rundll32", vec!["url.dll,FileProtocolHandler", url]);
    #[cfg(not(any(target_os = "macos", target_os = "windows")))]
    let command = ("xdg-open", vec![url]);

    if let Err(error) = std::process::Command::new(command.0)
        .args(command.1)
        .spawn()
    {
        eprintln!("Open the inspector URL manually ({error})");
    }
}
