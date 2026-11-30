//! A small HTTP/1.1 server for the tests: one request per connection, plain
//! or with a self-signed certificate. Routes:
//!
//! - `/echo`: the request as JSON (`method`, `path`, `headers`, `body`)
//! - `/redirect/N`: 302 to `/redirect/N-1`, `200` at 0
//! - `/see-other`: 303 to `/echo`
//! - `/jump?to=URL`: 302 to URL
//! - `/slow`: answers after 5 s
//! - `/stall`: headers and a first chunk, then nothing for 30 s
//! - `/big?n=N`: N bytes of `a`
//! - `/text`, `/binary`, `/untyped-json`, `/untyped-text`, `/untyped-binary`,
//!   `/claims-json`
#![allow(dead_code, clippy::unwrap_used, clippy::expect_used)]

use std::collections::BTreeMap;
use std::sync::Arc;
use std::sync::atomic::{AtomicUsize, Ordering};
use std::time::Duration;

use tokio::io::{AsyncRead, AsyncReadExt, AsyncWrite, AsyncWriteExt};
use tokio::net::TcpListener;
use tokio::task::JoinHandle;

pub struct Server {
    address: std::net::SocketAddr,
    scheme: &'static str,
    count: Arc<AtomicUsize>,
    task: JoinHandle<()>,
}

impl Drop for Server {
    fn drop(&mut self) {
        self.task.abort();
    }
}

impl Server {
    pub async fn start() -> Self {
        Self::spawn(None).await
    }

    /// With a certificate no client trusts.
    pub async fn start_tls() -> Self {
        let _ = rustls::crypto::ring::default_provider().install_default();
        let certified = rcgen::generate_simple_self_signed(vec!["127.0.0.1".to_owned()]).unwrap();
        let key = rustls::pki_types::PrivateKeyDer::try_from(certified.signing_key.serialize_der())
            .unwrap();
        let config = rustls::ServerConfig::builder()
            .with_no_client_auth()
            .with_single_cert(vec![certified.cert.der().clone()], key)
            .unwrap();
        Self::spawn(Some(tokio_rustls::TlsAcceptor::from(Arc::new(config)))).await
    }

    async fn spawn(tls: Option<tokio_rustls::TlsAcceptor>) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let address = listener.local_addr().unwrap();
        let count = Arc::new(AtomicUsize::new(0));
        let counter = count.clone();
        let scheme = if tls.is_some() { "https" } else { "http" };
        let task = tokio::spawn(async move {
            loop {
                let Ok((stream, _)) = listener.accept().await else {
                    return;
                };
                let counter = counter.clone();
                let tls = tls.clone();
                tokio::spawn(async move {
                    match tls {
                        None => {
                            let _ = serve(stream, &counter).await;
                        }
                        Some(acceptor) => {
                            if let Ok(stream) = acceptor.accept(stream).await {
                                let _ = serve(stream, &counter).await;
                            }
                        }
                    }
                });
            }
        });
        Self {
            address,
            scheme,
            count,
            task,
        }
    }

    pub fn url(&self, path: &str) -> String {
        format!("{}://{}{path}", self.scheme, self.address)
    }

    /// Requests that were read completely.
    pub fn requests(&self) -> usize {
        self.count.load(Ordering::SeqCst)
    }
}

struct Incoming {
    method: String,
    target: String,
    headers: BTreeMap<String, String>,
    body: Vec<u8>,
}

async fn read_request<S: AsyncRead + Unpin>(stream: &mut S) -> std::io::Result<Option<Incoming>> {
    let mut buffer = Vec::new();
    let mut chunk = [0u8; 4096];
    let end = loop {
        if let Some(at) = buffer.windows(4).position(|window| window == b"\r\n\r\n") {
            break at;
        }
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            return Ok(None);
        }
        buffer.extend_from_slice(&chunk[..read]);
    };
    let head = String::from_utf8_lossy(&buffer[..end]).into_owned();
    let mut lines = head.split("\r\n");
    let mut first = lines.next().unwrap_or("").split(' ');
    let method = first.next().unwrap_or("").to_owned();
    let target = first.next().unwrap_or("").to_owned();
    let mut headers: BTreeMap<String, String> = BTreeMap::new();
    for line in lines {
        if let Some((name, value)) = line.split_once(':') {
            headers
                .entry(name.trim().to_ascii_lowercase())
                .and_modify(|old| {
                    old.push_str(", ");
                    old.push_str(value.trim());
                })
                .or_insert_with(|| value.trim().to_owned());
        }
    }
    let length: usize = headers
        .get("content-length")
        .and_then(|value| value.parse().ok())
        .unwrap_or(0);
    let mut body = buffer[end + 4..].to_vec();
    while body.len() < length {
        let read = stream.read(&mut chunk).await?;
        if read == 0 {
            break;
        }
        body.extend_from_slice(&chunk[..read]);
    }
    body.truncate(length);
    Ok(Some(Incoming {
        method,
        target,
        headers,
        body,
    }))
}

async fn reply<S: AsyncWrite + Unpin>(
    stream: &mut S,
    status: &str,
    headers: &[(&str, String)],
    body: &[u8],
) -> std::io::Result<()> {
    let mut head = format!("HTTP/1.1 {status}\r\nConnection: close\r\n");
    for (name, value) in headers {
        head.push_str(&format!("{name}: {value}\r\n"));
    }
    head.push_str(&format!("Content-Length: {}\r\n\r\n", body.len()));
    stream.write_all(head.as_bytes()).await?;
    stream.write_all(body).await?;
    stream.shutdown().await
}

fn query(target: &str, key: &str) -> Option<String> {
    let (_, query) = target.split_once('?')?;
    query
        .split('&')
        .find_map(|pair| pair.strip_prefix(&format!("{key}=")))
        .map(str::to_owned)
}

async fn serve<S: AsyncRead + AsyncWrite + Unpin>(
    mut stream: S,
    count: &AtomicUsize,
) -> std::io::Result<()> {
    let Some(request) = read_request(&mut stream).await? else {
        return Ok(());
    };
    count.fetch_add(1, Ordering::SeqCst);
    let path = request.target.split('?').next().unwrap_or("").to_owned();
    let json = || vec![("Content-Type", "application/json".to_owned())];
    match path.as_str() {
        "/echo" => {
            let body = serde_json::json!({
                "method": request.method,
                "path": request.target,
                "headers": request.headers,
                "body": String::from_utf8_lossy(&request.body),
            });
            reply(&mut stream, "200 OK", &json(), body.to_string().as_bytes()).await
        }
        "/see-other" => {
            reply(
                &mut stream,
                "303 See Other",
                &[("Location", "/echo".to_owned())],
                b"",
            )
            .await
        }
        "/jump" => {
            let to = query(&request.target, "to").unwrap_or_default();
            reply(&mut stream, "302 Found", &[("Location", to)], b"").await
        }
        "/slow" => {
            tokio::time::sleep(Duration::from_secs(5)).await;
            reply(&mut stream, "200 OK", &[], b"late").await
        }
        "/stall" => {
            stream
                .write_all(
                    b"HTTP/1.1 200 OK\r\nContent-Type: text/plain\r\nContent-Length: 1000000\r\n\r\nfirst chunk",
                )
                .await?;
            stream.flush().await?;
            tokio::time::sleep(Duration::from_secs(30)).await;
            Ok(())
        }
        "/big" => {
            let length: usize = query(&request.target, "n")
                .and_then(|n| n.parse().ok())
                .unwrap_or(0);
            let head = format!(
                "HTTP/1.1 200 OK\r\nConnection: close\r\nContent-Type: text/plain\r\nContent-Length: {length}\r\n\r\n"
            );
            stream.write_all(head.as_bytes()).await?;
            let block = vec![b'a'; 16 * 1024];
            let mut left = length;
            while left > 0 {
                let part = left.min(block.len());
                if stream.write_all(&block[..part]).await.is_err() {
                    return Ok(());
                }
                left -= part;
            }
            stream.shutdown().await
        }
        "/text" => {
            reply(
                &mut stream,
                "200 OK",
                &[("Content-Type", "text/plain; charset=utf-8".to_owned())],
                b"hello",
            )
            .await
        }
        "/binary" => {
            let bytes: Vec<u8> = (0..=255).collect();
            reply(
                &mut stream,
                "200 OK",
                &[("Content-Type", "application/octet-stream".to_owned())],
                &bytes,
            )
            .await
        }
        "/untyped-json" => reply(&mut stream, "200 OK", &[], b"{\"a\": [1, 2]}").await,
        "/untyped-text" => reply(&mut stream, "200 OK", &[], "plain words, é".as_bytes()).await,
        "/untyped-binary" => reply(&mut stream, "200 OK", &[], &[0x89, 0x50, 0, 1, 2, 0xff]).await,
        "/claims-json" => reply(&mut stream, "200 OK", &json(), b"not json at all").await,
        other => match other
            .strip_prefix("/redirect/")
            .and_then(|n| n.parse::<u32>().ok())
        {
            Some(0) => reply(&mut stream, "200 OK", &[], b"done").await,
            Some(n) => {
                reply(
                    &mut stream,
                    "302 Found",
                    &[("Location", format!("/redirect/{}", n - 1))],
                    b"",
                )
                .await
            }
            None => reply(&mut stream, "404 Not Found", &[], b"no such route").await,
        },
    }
}
