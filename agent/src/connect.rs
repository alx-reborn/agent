//! The socket and the clock around [`Session`].

use std::{
    io::ErrorKind,
    net::{TcpStream, ToSocketAddrs},
    thread,
    time::{Duration, Instant},
};

use tungstenite::{
    Error, HandshakeError, Message as Frame, WebSocket, client::IntoClientRequest,
    client_tls_with_config, http::HeaderValue, protocol::WebSocketConfig, stream::MaybeTlsStream,
};

use crate::{
    protocol::{self, MAX_FRAME, Message},
    session::{Action, Session, backoff},
    stats::Sampler,
    store::Node,
    update::Updater,
    url::{self, Central},
};

const NETWORK_TIMEOUT: Duration = Duration::from_secs(10);
/// How often the clock is looked at while nothing arrives.
const TICK: Duration = Duration::from_secs(1);
const FATAL_WAIT: Duration = Duration::from_secs(10 * 60);

type Socket = WebSocket<MaybeTlsStream<TcpStream>>;

enum End {
    Retry { reason: String, welcomed: bool },
    Fatal(String),
}

/// Stays connected for as long as the program runs. Returns only on a fatal error.
pub fn run(node: &Node) -> Result<(), String> {
    let central = url::parse(&node.url)?;
    let mut token =
        HeaderValue::from_str(&node.token).map_err(|_| "the saved token is not valid")?;
    token.set_sensitive(true);
    let hello = protocol::encode(&Message::Hello {
        name: hostname(),
        os: std::env::consts::OS.into(),
        version: env!("CARGO_PKG_VERSION").into(),
    });
    println!("connecting to {}", central.socket_url);
    let mut updater = Updater::new();
    let mut failures = 0;
    loop {
        updater.poll();
        let end = match open(&central, &token) {
            Ok((socket, tcp)) => serve(socket, &tcp, &hello, &central, &mut updater),
            Err(reason) => End::Retry {
                reason,
                welcomed: false,
            },
        };
        let (reason, welcomed) = match end {
            End::Fatal(message) => {
                // Most likely this version is too old for the Central: update before giving up.
                updater.check_now();
                if !updater.is_active() {
                    return Err(message);
                }
                // Exiting would make the service restart it every few seconds.
                println!("{message}; waiting for an update");
                thread::sleep(FATAL_WAIT);
                continue;
            }
            End::Retry { reason, welcomed } => (reason, welcomed),
        };
        if welcomed {
            failures = 0;
        }
        let wait = backoff(failures);
        failures = failures.saturating_add(1);
        println!("disconnected: {reason}; retrying in {} s", wait.as_secs());
        thread::sleep(wait);
    }
}

/// Returns the WebSocket and a handle on its TCP stream, to change timeouts.
fn open(central: &Central, token: &HeaderValue) -> Result<(Socket, TcpStream), String> {
    let text = |e: std::io::Error| e.to_string();
    let mut last = "the host has no address".to_string();
    let mut stream = None;
    for address in (central.host.as_str(), central.port)
        .to_socket_addrs()
        .map_err(text)?
    {
        match TcpStream::connect_timeout(&address, NETWORK_TIMEOUT) {
            Ok(connected) => {
                stream = Some(connected);
                break;
            }
            Err(e) => last = e.to_string(),
        }
    }
    let stream = stream.ok_or(last)?;
    stream
        .set_read_timeout(Some(NETWORK_TIMEOUT))
        .map_err(text)?;
    stream
        .set_write_timeout(Some(NETWORK_TIMEOUT))
        .map_err(text)?;
    let handle = stream.try_clone().map_err(text)?;

    let mut request = central
        .socket_url
        .as_str()
        .into_client_request()
        .map_err(|e| e.to_string())?;
    request.headers_mut().insert("x-alx-token", token.clone());
    let config = WebSocketConfig::default()
        .max_message_size(Some(MAX_FRAME))
        .max_frame_size(Some(MAX_FRAME));
    match client_tls_with_config(request, stream, Some(config), None) {
        Ok((socket, _)) => Ok((socket, handle)),
        Err(HandshakeError::Failure(e)) => Err(e.to_string()),
        Err(HandshakeError::Interrupted(_)) => Err("the handshake timed out".into()),
    }
}

fn serve(
    mut socket: Socket,
    tcp: &TcpStream,
    hello: &str,
    central: &Central,
    updater: &mut Updater,
) -> End {
    let mut welcomed = false;
    let retry = |reason: String, welcomed| End::Retry { reason, welcomed };
    if let Err(e) = tcp.set_read_timeout(Some(TICK)) {
        return retry(e.to_string(), welcomed);
    }
    if let Err(e) = socket.send(Frame::text(hello)) {
        return retry(e.to_string(), welcomed);
    }
    let start = Instant::now();
    let mut session = Session::new(Duration::ZERO);
    let mut sampler = Sampler::default();
    loop {
        updater.poll();
        let mut actions = match socket.read() {
            Ok(Frame::Text(text)) => session.on_text(&text, start.elapsed()),
            // Frames must be text: an empty one is refused as invalid.
            Ok(Frame::Binary(_)) => session.on_text("", start.elapsed()),
            Ok(Frame::Close(_)) => return retry("closed by the Central".into(), welcomed),
            Ok(_) => {
                session.heard(start.elapsed());
                vec![]
            }
            Err(Error::Io(e))
                if matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) =>
            {
                vec![]
            }
            Err(e) => return retry(e.to_string(), welcomed),
        };
        actions.extend(session.tick(start.elapsed()));
        for action in actions {
            match action {
                Action::Send(message) => {
                    if let Err(e) = socket.send(Frame::text(protocol::encode(&message))) {
                        return retry(e.to_string(), welcomed);
                    }
                }
                Action::Connected => {
                    welcomed = true;
                    println!("connected to {}", central.socket_url);
                }
                Action::Report => {
                    // Nothing to send where the PC cannot be read.
                    let Some(stats) = sampler.sample() else {
                        continue;
                    };
                    let message = protocol::encode(&Message::Stats(stats));
                    if let Err(e) = socket.send(Frame::text(message)) {
                        return retry(e.to_string(), welcomed);
                    }
                }
                Action::Close(reason) => {
                    // Best effort: the connection is being dropped anyway.
                    let _ = socket.close(None);
                    let _ = socket.flush();
                    return retry(reason, welcomed);
                }
                Action::Fatal(message) => return End::Fatal(message),
            }
        }
    }
}

fn hostname() -> String {
    std::fs::read_to_string("/proc/sys/kernel/hostname")
        .ok()
        .map(|name| name.trim().to_string())
        .filter(|name| !name.is_empty())
        .unwrap_or_else(|| "unknown".into())
}
