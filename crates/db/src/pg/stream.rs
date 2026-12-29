//! The bytes between here and the server: a socket, with or without TLS, that never waits longer than the program may.
use super::address::{Address, Safety};
use crate::Going;
use std::io::{self, ErrorKind, Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::mpsc::{channel, RecvTimeoutError};
use std::sync::Arc;
use std::time::{Duration, Instant};
use tanda_core::Error;

/// After this time without news, whoever waits asks whether it may go on.
const PIECE: Duration = Duration::from_millis(50);
/// To find a server and reach it
const REACH: Duration = Duration::from_secs(15);

type Tls = rustls::StreamOwned<rustls::ClientConnection, TcpStream>;

pub enum Stream {
    Plain(TcpStream),
    Tls(Box<Tls>),
}

pub fn network(msg: impl Into<String>) -> Error {
    Error::new("R013", msg)
}

fn waits(e: &io::Error) -> bool {
    matches!(e.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut | ErrorKind::Interrupted)
}

/// Finding a name and reaching an address cannot be stopped, so another thread does it.
fn reach(host: &str, port: u16, going: Going) -> Result<TcpStream, Error> {
    let (send, receive) = channel();
    let name = host.to_string();
    std::thread::spawn(move || {
        let try_all = || -> io::Result<TcpStream> {
            let mut last = io::Error::new(ErrorKind::NotFound, "this name has no address");
            for address in (&*name, port).to_socket_addrs()? {
                match TcpStream::connect_timeout(&address, REACH) {
                    Ok(stream) => return Ok(stream),
                    Err(e) => last = e,
                }
            }
            Err(last)
        };
        let _ = send.send(try_all());
    });
    let end = Instant::now() + REACH;
    loop {
        match receive.recv_timeout(PIECE) {
            Ok(Ok(stream)) => return Ok(stream),
            Ok(Err(e)) if e.kind() == ErrorKind::ConnectionRefused => {
                return Err(network(format!("no database answers at {host}:{port}: the connection was refused")))
            }
            Ok(Err(e)) => return Err(network(format!("cannot reach the database at {host}:{port}: {}", e.kind()))),
            Err(RecvTimeoutError::Timeout) if Instant::now() < end => going()?,
            Err(_) => return Err(network(format!("the database at {host}:{port} does not answer"))),
        }
    }
}

/// Encrypts, and trusts everybody. Only for `sslmode=require`, which says so.
#[derive(Debug)]
struct Anybody(Arc<rustls::crypto::CryptoProvider>);

impl rustls::client::danger::ServerCertVerifier for Anybody {
    fn verify_server_cert(
        &self,
        _: &rustls::pki_types::CertificateDer<'_>,
        _: &[rustls::pki_types::CertificateDer<'_>],
        _: &rustls::pki_types::ServerName<'_>,
        _: &[u8],
        _: rustls::pki_types::UnixTime,
    ) -> Result<rustls::client::danger::ServerCertVerified, rustls::Error> {
        Ok(rustls::client::danger::ServerCertVerified::assertion())
    }
    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        signed: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, signed, &self.0.signature_verification_algorithms)
    }
    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &rustls::pki_types::CertificateDer<'_>,
        signed: &rustls::DigitallySignedStruct,
    ) -> Result<rustls::client::danger::HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, signed, &self.0.signature_verification_algorithms)
    }
    fn supported_verify_schemes(&self) -> Vec<rustls::SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

/// What is trusted: `roots` is the text of a file with certificates, or None for the ones that browsers trust.
fn config(safety: Safety, roots: Option<&[u8]>) -> Result<Arc<rustls::ClientConfig>, Error> {
    use rustls::pki_types::pem::PemObject;
    // The same as for https, so that the command holds it once
    #[allow(deprecated)]
    let provider = Arc::new(rustls::crypto::ring::default_provider());
    let builder = rustls::ClientConfig::builder_with_provider(provider.clone())
        .with_safe_default_protocol_versions()
        .map_err(|e| network(e.to_string()))?;
    if safety == Safety::Encrypted && roots.is_none() {
        let builder = builder.dangerous().with_custom_certificate_verifier(Arc::new(Anybody(provider)));
        return Ok(Arc::new(builder.with_no_client_auth()));
    }
    let mut store = rustls::RootCertStore::empty();
    match roots {
        Some(text) => {
            for cert in rustls::pki_types::CertificateDer::pem_slice_iter(text) {
                let cert = cert.map_err(|_| network("the file of sslrootcert has a certificate that cannot be read"))?;
                store.add(cert).map_err(|e| network(format!("a certificate of sslrootcert cannot be used: {e}")))?;
            }
            if store.is_empty() {
                return Err(network("the file of sslrootcert has no certificate"));
            }
        }
        None => store.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned()),
    }
    Ok(Arc::new(builder.with_root_certificates(store).with_no_client_auth()))
}

impl Stream {
    pub fn open(address: &Address, roots: Option<&[u8]>, going: Going) -> Result<Stream, Error> {
        let tcp = reach(&address.host, address.port, going)?;
        let set = tcp.set_nodelay(true).and_then(|()| tcp.set_read_timeout(Some(PIECE))).and_then(|()| tcp.set_write_timeout(Some(PIECE)));
        set.map_err(|e| network(e.kind().to_string()))?;
        let mut stream = Stream::Plain(tcp);
        if address.safety == Safety::Off {
            return Ok(stream);
        }
        // The server says in one byte whether it can.
        stream.send(&[0, 0, 0, 8, 4, 210, 22, 47], going)?;
        let mut answer = [0];
        while stream.receive(&mut answer, going)? == 0 {}
        if answer[0] != b'S' {
            let msg = format!(
                "the database at {} speaks no encryption, so others could read what is sent: ?sslmode=disable at the end of its address allows that",
                address.host
            );
            return Err(network(msg));
        }
        let Stream::Plain(tcp) = stream else { return Err(network("no socket")) };
        let name = rustls::pki_types::ServerName::try_from(address.host.clone())
            .map_err(|_| network("the host has a name that no certificate can have"))?;
        let conn = rustls::ClientConnection::new(config(address.safety, roots)?, name).map_err(|e| network(e.to_string()))?;
        let mut tls = Box::new(rustls::StreamOwned::new(conn, tcp));
        while tls.conn.is_handshaking() {
            match tls.conn.complete_io(&mut tls.sock) {
                Ok(_) => {}
                Err(e) if waits(&e) => going()?,
                Err(e) => {
                    let msg = format!("the database at {} is not protected as it should: {e}", address.host);
                    let hint = if e.to_string().contains("UnknownIssuer") {
                        "; ?sslrootcert=FILE names the certificate of who signed it"
                    } else {
                        ""
                    };
                    return Err(network(msg + hint));
                }
            }
        }
        Ok(Stream::Tls(tls))
    }

    /// Sends all of it.
    pub fn send(&mut self, mut data: &[u8], going: Going) -> Result<(), Error> {
        while !data.is_empty() {
            let sent = match self {
                Stream::Plain(s) => s.write(data),
                Stream::Tls(s) => s.write(data),
            };
            match sent {
                Ok(0) => return Err(gone()),
                Ok(n) => data = &data[n..],
                Err(e) if waits(&e) => going()?,
                Err(_) => return Err(gone()),
            }
        }
        if let Stream::Tls(s) = self {
            loop {
                match s.flush() {
                    Ok(()) => break,
                    Err(e) if waits(&e) => going()?,
                    Err(_) => return Err(gone()),
                }
            }
        }
        Ok(())
    }

    /// Waits until something is there, and says how much.
    pub fn receive(&mut self, into: &mut [u8], going: Going) -> Result<usize, Error> {
        loop {
            let read = match self {
                Stream::Plain(s) => s.read(into),
                Stream::Tls(s) => s.read(into),
            };
            match read {
                Ok(0) => return Err(gone()),
                Ok(n) => return Ok(n),
                Err(e) if waits(&e) => going()?,
                Err(_) => return Err(gone()),
            }
        }
    }

    /// Did the server hang up, or say something that nobody asked for? Asked before a connection is used that was idle.
    pub fn is_quiet(&self) -> bool {
        let tcp = match self {
            Stream::Plain(s) => s,
            Stream::Tls(s) => &s.sock,
        };
        if tcp.set_nonblocking(true).is_err() {
            return false;
        }
        let quiet = matches!(tcp.peek(&mut [0]), Err(e) if e.kind() == ErrorKind::WouldBlock);
        tcp.set_nonblocking(false).is_ok() && quiet
    }
}

pub fn gone() -> Error {
    network("the database has closed the connection")
}

/// Asks the server to end what a connection is doing. It has no answer, and that it did not work is no error either.
pub fn cancel(address: &Address, key: &[u8]) {
    let Ok(mut tcp) = reach(&address.host, address.port, &|| Ok(())) else { return };
    let mut message = ((8 + key.len()) as u32).to_be_bytes().to_vec();
    message.extend(80877102u32.to_be_bytes());
    message.extend(key);
    let _ = tcp.write_all(&message);
    let _ = tcp.set_read_timeout(Some(Duration::from_secs(1)));
    let _ = tcp.read(&mut [0]);
}
