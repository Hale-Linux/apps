//! As much of HTTP as a browser needs to load one page and to post messages. Everything else is refused.

use std::{
    io::{self, Read, Write},
    net::TcpStream,
    time::{Duration, Instant},
};

/// The most that may stand before the content.
const HEAD: usize = 8 * 1024;
/// The largest message: one piece of a file and what belongs to it.
pub const BODY: usize = (1 << 20) + 8 * 1024;
/// How long somebody may take to say what they want.
const HEAD_TIME: Duration = Duration::from_secs(20);
const BODY_TIME: Duration = Duration::from_secs(90);

/// What somebody wants.
#[derive(Debug, PartialEq, Eq)]
pub struct Request {
    /// `true` for POST, `false` for GET.
    pub post: bool,
    /// The path, without anything after a question mark.
    pub path: String,
    /// The `Host` they believe to talk to.
    pub host: String,
    /// The page the request comes from, if the browser says so.
    pub origin: Option<String>,
    /// The content.
    pub body: Vec<u8>,
    /// They want to go on on the same line.
    pub stays: bool,
}

/// Why a request was not understood.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Bad {
    /// The line ended or was too slow. There is nobody to answer.
    Gone,
    /// It is not HTTP as we speak it.
    Nonsense,
    /// It is too long.
    Long,
}

/// The beginning of a request.
struct Head {
    request: Request,
    length: usize,
}

fn parse(head: &[u8]) -> Result<Head, Bad> {
    let text = std::str::from_utf8(head).map_err(|_| Bad::Nonsense)?;
    let mut lines = text.split("\r\n");
    let mut first = lines.next().ok_or(Bad::Nonsense)?.split(' ');
    let (method, target, version) = (first.next(), first.next(), first.next());
    let post = match method {
        Some("GET") => false,
        Some("POST") => true,
        _ => return Err(Bad::Nonsense),
    };
    let target = target.filter(|t| t.starts_with('/')).ok_or(Bad::Nonsense)?;
    if first.next().is_some() || !matches!(version, Some("HTTP/1.1" | "HTTP/1.0")) {
        return Err(Bad::Nonsense);
    }
    let path = target.split('?').next().unwrap_or("/").to_owned();
    let (mut host, mut origin, mut length, mut stays) = (None, None, None, version == Some("HTTP/1.1"));
    for line in lines.filter(|l| !l.is_empty()) {
        let (name, value) = line.split_once(':').ok_or(Bad::Nonsense)?;
        let value = value.trim();
        match name.to_ascii_lowercase().as_str() {
            "host" if host.is_none() => host = Some(value.to_owned()),
            "origin" if origin.is_none() => origin = Some(value.to_owned()),
            "content-length" if length.is_none() && value.bytes().all(|b| b.is_ascii_digit()) => {
                length = Some(value.parse::<usize>().map_err(|_| Bad::Long)?);
            }
            // Two different answers to the same question, or a length that is only told later.
            "host" | "origin" | "content-length" | "transfer-encoding" => return Err(Bad::Nonsense),
            "connection" if value.eq_ignore_ascii_case("close") => stays = false,
            _ => {}
        }
    }
    let length = length.unwrap_or(0);
    if length > BODY {
        return Err(Bad::Long);
    }
    if !post && length > 0 {
        return Err(Bad::Nonsense);
    }
    let host = host.ok_or(Bad::Nonsense)?;
    Ok(Head { request: Request { post, path, host, origin, body: Vec::new(), stays }, length })
}

/// A line to a browser.
pub struct Line {
    stream: TcpStream,
    rest: Vec<u8>,
}

impl Line {
    /// Takes over a connection.
    pub fn new(stream: TcpStream) -> io::Result<Self> {
        stream.set_nodelay(true)?;
        stream.set_write_timeout(Some(Duration::from_secs(60)))?;
        Ok(Self { stream, rest: Vec::new() })
    }

    /// Reads more. Slow drops do not keep a line open: the time is for everything together.
    fn more(&mut self, until: Instant) -> Result<(), Bad> {
        let left = until.saturating_duration_since(Instant::now());
        if left.is_zero() {
            return Err(Bad::Gone);
        }
        self.stream.set_read_timeout(Some(left)).map_err(|_| Bad::Gone)?;
        let mut piece = [0; 32 * 1024];
        match self.stream.read(&mut piece) {
            Ok(0) | Err(_) => Err(Bad::Gone),
            Ok(n) => {
                self.rest.extend_from_slice(&piece[..n]);
                Ok(())
            }
        }
    }

    /// The next request.
    pub fn request(&mut self) -> Result<Request, Bad> {
        let until = Instant::now() + HEAD_TIME;
        let end = loop {
            if let Some(at) = self.rest.windows(4).position(|w| w == b"\r\n\r\n") {
                break at;
            }
            if self.rest.len() > HEAD {
                return Err(Bad::Long);
            }
            self.more(until)?;
        };
        let Head { mut request, length } = parse(&self.rest[..end])?;
        self.rest.drain(..end + 4);
        let until = Instant::now() + BODY_TIME;
        while self.rest.len() < length {
            self.more(until)?;
        }
        request.body = self.rest.drain(..length).collect();
        Ok(request)
    }

    /// Answers.
    pub fn answer(&mut self, status: u16, kind: &str, body: &[u8], stays: bool) -> io::Result<()> {
        let word = match status {
            200 => "OK",
            400 => "Bad Request",
            403 => "Forbidden",
            404 => "Not Found",
            413 => "Content Too Large",
            _ => "Error",
        };
        // Nothing is kept, nothing is loaded from elsewhere, and no other page can show or use this one.
        let head = format!(
            "HTTP/1.1 {status} {word}\r\nContent-Type: {kind}\r\nContent-Length: {}\r\nConnection: {}\r\n\
             Cache-Control: no-store\r\nX-Content-Type-Options: nosniff\r\nReferrer-Policy: no-referrer\r\n\
             Cross-Origin-Resource-Policy: same-origin\r\nContent-Security-Policy: default-src 'none'; img-src data:; \
             script-src 'self'; style-src 'self'; connect-src 'self'; base-uri 'none'; form-action 'none'; \
             frame-ancestors 'none'\r\n\r\n",
            body.len(),
            if stays { "keep-alive" } else { "close" }
        );
        self.stream.write_all(head.as_bytes())?;
        self.stream.write_all(body)?;
        self.stream.flush()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_browser_is_understood() {
        let h =
            parse(b"POST /m?x=1 HTTP/1.1\r\nHost: 192.168.1.4:4253\r\nOrigin: http://a\r\nContent-Length: 12").unwrap();
        assert_eq!((h.length, h.request.post, h.request.path.as_str(), h.request.stays), (12, true, "/m", true));
        assert_eq!(h.request.host, "192.168.1.4:4253");
    }

    #[test]
    fn everything_else_is_not() {
        for bad in [
            "PUT / HTTP/1.1\r\nHost: a",
            "GET / HTTP/1.1",
            "GET http://b/ HTTP/1.1\r\nHost: a",
            "GET / HTTP/1.1\r\nHost: a\r\nHost: b",
            "POST / HTTP/1.1\r\nHost: a\r\nTransfer-Encoding: chunked",
            "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: 1\r\nContent-Length: 2",
            "POST / HTTP/1.1\r\nHost: a\r\nContent-Length: +1",
            "GET / HTTP/1.1\r\nHost: a\r\nContent-Length: 5",
            "GET /  HTTP/1.1\r\nHost: a",
            "",
        ] {
            assert_eq!(parse(bad.as_bytes()).err(), Some(Bad::Nonsense), "{bad}");
        }
        let long = format!("POST / HTTP/1.1\r\nHost: a\r\nContent-Length: {}", BODY + 1);
        assert_eq!(parse(long.as_bytes()).err(), Some(Bad::Long));
    }
}
