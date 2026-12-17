//! The Central's address. Pure.

use tungstenite::http::Uri;

#[derive(Debug, PartialEq)]
pub struct Central {
    /// Where the WebSocket is opened.
    pub socket_url: String,
    pub host: String,
    pub port: u16,
    /// True when the token would travel unencrypted to another machine.
    pub exposed: bool,
}

pub fn parse(url: &str) -> Result<Central, String> {
    let bad = || "the url must look like http://host:4000 or https://host".to_string();
    let (scheme, rest) = url.split_once("://").ok_or_else(bad)?;
    let (ws, default_port) = match scheme {
        "http" => ("ws", 80),
        "https" => ("wss", 443),
        _ => return Err(bad()),
    };
    if rest.contains(['@', '?', '#']) {
        return Err(bad());
    }
    let socket_url = format!("{ws}://{}/node/websocket", rest.trim_end_matches('/'));
    let uri: Uri = socket_url.parse().map_err(|_| bad())?;
    let host = uri
        .host()
        .unwrap_or("")
        .trim_matches(['[', ']'])
        .to_string();
    if host.is_empty() {
        return Err(bad());
    }
    let local = host == "localhost"
        || host
            .parse::<std::net::IpAddr>()
            .is_ok_and(|ip| ip.is_loopback());
    Ok(Central {
        port: uri.port_u16().unwrap_or(default_port),
        exposed: ws == "ws" && !local,
        socket_url,
        host,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_the_socket_url() {
        let c = parse("http://desk:4000/").unwrap();
        assert_eq!(c.socket_url, "ws://desk:4000/node/websocket");
        assert_eq!((c.host.as_str(), c.port, c.exposed), ("desk", 4000, true));
        let c = parse("https://example.org").unwrap();
        assert_eq!(c.socket_url, "wss://example.org/node/websocket");
        assert_eq!((c.port, c.exposed), (443, false));
    }

    #[test]
    fn plain_http_is_fine_only_on_this_machine() {
        for url in [
            "http://localhost:4000",
            "http://127.0.0.1",
            "http://[::1]:4000",
        ] {
            assert!(!parse(url).unwrap().exposed, "{url}");
        }
        assert!(parse("http://localhost.example.org").unwrap().exposed);
    }

    #[test]
    fn refuses_other_things() {
        for url in [
            "desk:4000",
            "ws://desk",
            "http://",
            "http://user:secret@desk",
            "http://desk?x=1",
            "http://a b",
        ] {
            assert!(parse(url).is_err(), "{url}");
        }
    }
}
