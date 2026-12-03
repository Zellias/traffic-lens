"use strict";

const $ = (id) => document.getElementById(id);
const incomingKey = location.hash.slice(1);
if (incomingKey) {
  sessionStorage.setItem("traffic-lens-key", incomingKey);
  history.replaceState(null, "", location.pathname);
}
const key = sessionStorage.getItem("traffic-lens-key");
let config;
let rows = [];
let revision;
let kind = "all";
let tab = "headers";
let selected;
let current;
let detailVersion;
let detailRequest = 0;
let clearing = false;

function el(tag, text, className) {
  const node = document.createElement(tag);
  if (text !== undefined) node.textContent = text;
  if (className) node.className = className;
  return node;
}

async function api(path, method = "GET") {
  const response = await fetch("/api/" + path, {
    method,
    headers: { Authorization: "Bearer " + key },
    cache: "no-store",
  });
  if (response.status === 401) throw new Error("Open the inspector URL printed by Traffic Lens.");
  if (!response.ok) throw new Error("Inspector request failed (" + response.status + ").");
  return response;
}

function amount(size) {
  if (size < 1024) return size + " B";
  if (size < 1024 * 1024) return (size / 1024).toFixed(1) + " KB";
  return (size / (1024 * 1024)).toFixed(1) + " MB";
}

function duration(ms) {
  if (ms === null) return "—";
  return ms < 1000 ? ms + " ms" : (ms / 1000).toFixed(2) + " s";
}

function address(row) {
  try {
    const url = new URL(row.url);
    if (!url.host) throw new Error();
    return [url.pathname + url.search, url.host];
  } catch {
    return [row.url, row.peer];
  }
}

function label(row) {
  if (row.kind === "websocket") return "WS";
  if (row.kind === "tunnel") return "TUNNEL";
  return row.method;
}

function renderRows() {
  const query = $("query").value.trim().toLowerCase();
  const shown = rows.filter((row) => {
    const protocol = kind === "all" || kind === row.kind ||
      (kind === "socket" && ["tcp", "udp", "tunnel"].includes(row.kind));
    return protocol && [row.url, row.peer, row.method, row.kind, row.status, row.state]
      .join(" ").toLowerCase().includes(query);
  });
  const focused = document.activeElement?.dataset.flow;
  const fragment = document.createDocumentFragment();
  for (const row of shown.slice().reverse()) {
    const tr = el("tr");
    tr.dataset.selected = String(row.id === selected);
    const button = el("button", undefined, "flow-button");
    button.type = "button";
    button.dataset.flow = row.id;
    button.setAttribute("aria-expanded", String(row.id === selected));
    button.setAttribute("aria-controls", "inspector");
    button.title = row.url;
    const badge = el("span", label(row), "kind");
    badge.dataset.kind = row.kind;
    const name = el("span", undefined, "name");
    const [path, host] = address(row);
    name.append(el("span", path), el("small", host));
    button.append(badge, name);
    const first = el("td");
    first.append(button);
    const status = el("td", row.status ?? row.state, "numeric");
    status.dataset.tone = row.status >= 400 || row.state === "Failed" ? "error"
      : row.status !== null || ["Open", "Closed"].includes(row.state) ? "good" : "";
    status.title = row.state;
    tr.append(first, status, el("td", amount(row.sent + row.received), "numeric"), el("td", duration(row.duration_ms), "numeric"));
    fragment.append(tr);
  }
  $("rows").replaceChildren(fragment);
  if (focused) $("rows").querySelector('[data-flow="' + focused + '"]')?.focus({ preventScroll: true });

  $("empty").hidden = shown.length > 0;
  $("empty-title").textContent = rows.length ? "No matching traffic" : "Waiting for traffic";
  $("empty-copy").textContent = rows.length ? "Change the protocol filter or search." : "Connect your device, then open an app to start capturing.";
  $("empty-connect").hidden = rows.length > 0;
  $("clear").disabled = rows.length === 0;
  $("count").textContent = (shown.length === rows.length ? rows.length : shown.length + " of " + rows.length) + " connections";
  const [sent, received] = shown.reduce(([sent, received], row) => [sent + row.sent, received + row.received], [0, 0]);
  $("total").textContent = amount(sent) + " sent · " + amount(received) + " received";
}

function pairs(title, items, pane) {
  const section = el("section");
  section.append(el("h3", title));
  if (items.length) {
    const list = el("dl");
    for (const [name, value] of items) {
      list.append(el("dt", name), el("dd", value));
    }
    section.append(list);
  } else {
    section.append(el("p", "None captured", "muted"));
  }
  pane.append(section);
}

function preview(data, node, pretty = true) {
  const suffix = data.format === "base64" ? " · Base64" : "";
  node.append(el("p", amount(data.bytes) + suffix + (data.truncated ? " · Preview truncated" : ""), "muted"));
  if (!data.bytes) {
    node.append(el("p", "No payload captured.", "muted"));
    return;
  }
  let text = data.content;
  if (pretty && data.format === "text") {
    try { text = JSON.stringify(JSON.parse(text), null, 2); } catch { /* Other text payloads. */ }
  }
  node.append(el("pre", text || "Payload preview unavailable."));
}

function renderDetail() {
  const pane = $("detail");
  const scroll = pane.scrollTop;
  pane.replaceChildren();
  if (!current) {
    pane.append(el("p", "Loading connection…", "muted"));
    return;
  }
  $("detail-title").textContent = current.url;
  $("detail-kind").textContent = label(current);
  $("detail-kind").dataset.kind = current.kind;
  const messages = ["websocket", "udp"].includes(current.kind);
  for (const button of $("tabs").querySelectorAll("button")) {
    button.hidden = button.dataset.tab === "messages" ? !messages
      : messages && ["request", "response"].includes(button.dataset.tab);
    button.setAttribute("aria-pressed", String(button.dataset.tab === tab));
  }
  if (tab === "headers") {
    pairs("Connection", [
      ["Peer", current.peer], ["Protocol", current.protocol],
      ["Started", new Date(current.started).toLocaleTimeString()],
      ["Status", [current.status, current.state].filter(Boolean).join(" · ")],
      ["Sent", amount(current.sent)], ["Received", amount(current.received)],
      ...(current.error ? [["Error", current.error]] : []),
    ], pane);
    if (["http", "websocket", "tunnel"].includes(current.kind)) {
      pairs("Request headers", current.request_headers, pane);
      pairs("Response headers", current.response_headers, pane);
    }
  } else if (tab === "messages") {
    for (const message of current.messages) {
      const row = el("div", undefined, "frame");
      row.append(el("h3", message.direction + " · " + message.opcode + " · " + new Date(message.at).toLocaleTimeString()));
      preview(message.preview, row, false);
      pane.append(row);
    }
    if (!current.messages.length) pane.append(el("p", "Waiting for messages.", "muted"));
    if (current.omitted_messages) pane.append(el("p", current.omitted_messages + " additional messages omitted.", "muted"));
  } else {
    preview(tab === "request" ? current.outgoing : current.incoming, pane);
  }
  pane.scrollTop = scroll;
}

async function loadDetail() {
  if (selected === undefined) return;
  const id = selected;
  const request = ++detailRequest;
  try {
    const next = await (await api("traffic/" + id)).json();
    if (id !== selected || request !== detailRequest) return;
    const version = JSON.stringify(next);
    if (version === detailVersion) return;
    current = next;
    detailVersion = version;
    renderDetail();
  } catch {
    if (id === selected && request === detailRequest) $("detail").textContent = "Connection details unavailable.";
  }
}

function select(id) {
  selected = id;
  current = undefined;
  detailVersion = undefined;
  tab = "headers";
  $("inspector").hidden = id === undefined;
  $("split").classList.toggle("has-selection", id !== undefined);
  renderRows();
  if (id !== undefined) {
    $("detail-title").textContent = rows.find((row) => row.id === id)?.url ?? "";
    $("detail-kind").textContent = "";
    renderDetail();
    void loadDetail();
  }
}

function connectionStatus(text, active) {
  if ($("live").textContent !== text) $("live").textContent = text;
  $("live").dataset.active = String(active);
}

async function refresh() {
  try {
    if (!clearing) {
      const response = await api("traffic" + (revision === undefined ? "" : "?since=" + revision));
      if (response.status !== 204 && !clearing) {
        const snapshot = await response.json();
        if (revision === undefined || snapshot.revision >= revision) {
          revision = snapshot.revision;
          rows = snapshot.rows;
          if (selected !== undefined && !rows.some((row) => row.id === selected)) select(undefined);
          else renderRows();
          await loadDetail();
        }
      }
      connectionStatus("Listening", true);
    }
  } catch (error) {
    connectionStatus("Offline", false);
    $("endpoints").textContent = error.message;
  } finally {
    setTimeout(refresh, 650);
  }
}

async function loadConfig() {
  config = await (await api("config")).json();
  $("endpoints").textContent = config.host + " · HTTP " + config.http + " · SOCKS5 " + config.socks;
  $("setup-mode").textContent = config.device
    ? "LAN capture is enabled for " + config.device + ". Use the same Wi-Fi network on both devices."
    : "The proxies are listening on this computer. For Android Emulator, enter 10.0.2.2 as the host. For a physical phone, start Traffic Lens with --lan and --device.";
  $("cert-url").textContent = config.certificate_url;
  const settings = $("settings");
  for (const [name, value] of [["Host", config.host], ["HTTP port", config.http], ["SOCKS5 port", config.socks]]) {
    settings.append(el("dt", name), el("dd", value, "numeric"));
  }
  $("download").disabled = false;
}

$("filters").addEventListener("click", (event) => {
  const button = event.target.closest("button[data-kind]");
  if (!button) return;
  kind = button.dataset.kind;
  for (const filter of $("filters").querySelectorAll("button")) {
    filter.setAttribute("aria-pressed", String(filter === button));
  }
  renderRows();
});
$("query").addEventListener("input", renderRows);
$("rows").addEventListener("click", (event) => {
  const button = event.target.closest("button[data-flow]");
  if (button) select(Number(button.dataset.flow));
});
$("tabs").addEventListener("click", (event) => {
  const button = event.target.closest("button[data-tab]");
  if (!button) return;
  tab = button.dataset.tab;
  $("detail").scrollTop = 0;
  renderDetail();
});
$("close").addEventListener("click", () => {
  const id = selected;
  select(undefined);
  $("rows").querySelector('[data-flow="' + id + '"]')?.focus();
});
$("clear").addEventListener("click", async () => {
  clearing = true;
  try {
    await api("clear", "POST");
    rows = [];
    revision = undefined;
    select(undefined);
  } catch (error) {
    $("endpoints").textContent = error.message;
  } finally {
    clearing = false;
  }
});
for (const id of ["setup", "empty-connect"]) $(id).addEventListener("click", () => $("connection-setup").showModal());
$("done").addEventListener("click", () => $("connection-setup").close());
$("download").addEventListener("click", async () => {
  try {
    const url = URL.createObjectURL(await (await api("ca")).blob());
    const link = el("a");
    link.href = url;
    link.download = "traffic-lens-ca.cer";
    link.click();
    setTimeout(() => URL.revokeObjectURL(url), 1000);
  } catch (error) {
    $("setup-error").hidden = false;
    $("setup-error").textContent = error.message;
  }
});

if (key) {
  loadConfig().catch((error) => { $("setup-mode").textContent = error.message; });
  void refresh();
} else {
  connectionStatus("Access key required", false);
  $("endpoints").textContent = "Open the inspector URL printed by Traffic Lens.";
  $("setup-mode").textContent = $("endpoints").textContent;
}
