// SPDX-License-Identifier: GPL-2.0-or-later
//! Fetches the certificate that Cobalt's Widevine part needs before its first protected film.
//!
//! A TV asks Google for it once, with a question that the sealed part of the chip has signed. Cobalt
//! keeps the answer in its home, and only the sealed part can use it. The program leaves the
//! connection to `curl`, which it starts through a shell with `popen`. Its cage has neither of them.
//! So `popen` here reads that one command, asks by itself and gives the program the answer to read, as
//! `curl` would have written it. Every other command is refused, and no command is ever run.
//!
//! The question goes out in the program's own words, only to `HOST` and only over TLS, with the roots
//! that came with the program. Nothing of the question or the answer gets into the log: both belong
//! to this one TV. The program asks on a thread of its own, which waits here for at most `PATIENCE` for each step.
//! `http` of Lumo Player reads the answer.
use rustls::pki_types::{CertificateDer, ServerName, pem::PemObject};
use rustls::{ClientConfig, ClientConnection, RootCertStore, StreamOwned};
use std::ffi::{CStr, c_char};
use std::fs::File;
use std::io::{BufReader, Error, ErrorKind, Read, Result, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::os::fd::{FromRawFd, IntoRawFd};
use std::path::Path;
use std::sync::Arc;
use std::time::Duration;

#[path = "../../../player/src/wire/http.rs"]
mod http;

const HOST: &str = "www.googleapis.com";
const FOLDER: &str = "/certificateprovisioning/";
const PATIENCE: Duration = Duration::from_secs(10);
/// A certificate with its key takes a few KB. A pipe of Linux holds 64 KiB without a reader.
const MOST: u64 = 60 * 1024;
/// Where the program has its roots, seen from its own folder.
const ROOTS: &str = "content/data/ssl/certs";

fn bad() -> Error {
    ErrorKind::InvalidData.into()
}

/// What the program wants to have asked: the path, and the fields that go with it.
#[derive(Debug, PartialEq)]
struct Question<'a> {
    path: &'a str,
    fields: Vec<&'a str>,
}

impl<'a> Question<'a> {
    /// Reads `curl -X POST -H "FIELD"... 'ADDRESS'`.
    fn read(command: &'a str) -> Option<Self> {
        let (fields, address) = command
            .strip_prefix("curl -X POST ")?
            .strip_suffix('\'')?
            .split_once('\'')?;
        let mut rest = fields.trim();
        let mut fields = Vec::new();
        while !rest.is_empty() {
            let (field, more) = rest.strip_prefix("-H \"")?.split_once('"')?;
            fields.push(field);
            rest = more.trim_start();
        }
        let path = address.strip_prefix("https://")?.strip_prefix(HOST)?;
        let is_plain = path.bytes().all(|b| b.is_ascii_graphic() && b != b'\'');
        let is_line = |field: &&str| field.bytes().all(|b| matches!(b, b' '..=b'~'));
        (path.starts_with(FOLDER) && is_plain && fields.iter().all(is_line))
            .then_some(Self { path, fields })
    }

    fn ask(&self, to: impl ToSocketAddrs, roots: RootCertStore) -> Result<Vec<u8>> {
        #[expect(deprecated, reason = "ring is the provider available on this TV")]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let config = ClientConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .map_err(Error::other)?
            .with_root_certificates(roots)
            .with_no_client_auth();
        let name = ServerName::try_from(HOST).map_err(Error::other)?;
        let session = ClientConnection::new(Arc::new(config), name).map_err(Error::other)?;
        let mut wire = StreamOwned::new(session, connect(to)?);
        let mut head = format!("POST {} HTTP/1.1\r\n", self.path);
        for field in &self.fields {
            head.push_str(field);
            head.push_str("\r\n");
        }
        head.push_str("Connection: close\r\n\r\n");
        wire.write_all(head.as_bytes())?;
        wire.flush()?;
        let mut answer = Vec::new();
        let body = http::response(BufReader::new(wire), None)?;
        body.take(MOST + 1).read_to_end(&mut answer)?;
        if answer.is_empty() || answer.len() as u64 > MOST {
            return Err(bad());
        }
        Ok(answer)
    }
}

fn connect(to: impl ToSocketAddrs) -> Result<TcpStream> {
    let mut last = ErrorKind::NotFound.into();
    for address in to.to_socket_addrs()? {
        match TcpStream::connect_timeout(&address, PATIENCE) {
            Ok(net) => {
                net.set_read_timeout(Some(PATIENCE))?;
                net.set_write_timeout(Some(PATIENCE))?;
                return Ok(net);
            }
            Err(error) => last = error,
        }
    }
    Err(last)
}

/// The roots in a folder with one file for each. A file that is none does not count.
fn roots(folder: &Path) -> Result<RootCertStore> {
    let mut roots = RootCertStore::empty();
    for entry in std::fs::read_dir(folder)? {
        if let Ok(root) = CertificateDer::from_pem_file(entry?.path()) {
            roots.add_parsable_certificates([root]);
        }
    }
    Ok(roots)
}

fn fetch(question: &Question) -> Result<Vec<u8>> {
    let program = std::env::current_exe()?;
    let roots = roots(&program.parent().ok_or_else(bad)?.join(ROOTS))?;
    question.ask((HOST, 443), roots)
}

/// Something to read `answer` from, up to its end.
fn hand_over(answer: &[u8]) -> Result<*mut libc::FILE> {
    let mut ends = [0; 2];
    // SAFETY: the call fills in the two ends. Each then has one owner.
    let (from, mut to) = unsafe {
        if libc::pipe2(ends.as_mut_ptr(), libc::O_CLOEXEC | libc::O_NONBLOCK) != 0 {
            return Err(Error::last_os_error());
        }
        (File::from_raw_fd(ends[0]), File::from_raw_fd(ends[1]))
    };
    // It fits, see `MOST`, so nobody has to read yet.
    to.write_all(answer)?;
    let from = from.into_raw_fd();
    // SAFETY: the new file owns this end from here on.
    let file = unsafe { libc::fdopen(from, c"r".as_ptr()) };
    if file.is_null() {
        // SAFETY: nobody else has it.
        unsafe { libc::close(from) };
        return Err(ErrorKind::OutOfMemory.into());
    }
    Ok(file)
}

/// The C library's `popen`, but only for the one command above.
#[unsafe(no_mangle)]
unsafe extern "C" fn popen(command: *const c_char, _: *const c_char) -> *mut libc::FILE {
    // SAFETY: the program gives a text that ends with a 0.
    let command = unsafe { CStr::from_ptr(command) }.to_str();
    let Some(question) = command.ok().and_then(Question::read) else {
        crate::say("refused: to run a command");
        return std::ptr::null_mut();
    };
    match fetch(&question).and_then(|answer| hand_over(&answer)) {
        Ok(file) => {
            crate::say("the TV has an answer to its question for a Widevine certificate");
            file
        }
        Err(error) => {
            crate::say(&format!("no Widevine certificate for the TV: {error}"));
            std::ptr::null_mut()
        }
    }
}

/// Belongs to `popen`: there is no process to wait for.
#[unsafe(no_mangle)]
unsafe extern "C" fn pclose(file: *mut libc::FILE) -> i32 {
    // SAFETY: the file is from `popen`, and the program is done with it.
    unsafe { libc::fclose(file) }
}

#[cfg(test)]
mod tests {
    use super::*;
    use rustls::{ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer};
    use std::net::TcpListener;

    const COMMAND: &str = "curl -X POST -H \"Host: www.googleapis.com\" -H \"Content-Length: 0\" \
        'https://www.googleapis.com/certificateprovisioning/v1/create?key=a&signedRequest=b-_'";

    #[test]
    fn only_the_one_command_is_read() {
        let question = Question::read(COMMAND).unwrap();
        assert_eq!(
            question.path,
            "/certificateprovisioning/v1/create?key=a&signedRequest=b-_"
        );
        assert_eq!(
            question.fields,
            ["Host: www.googleapis.com", "Content-Length: 0"]
        );
        for other in [
            "reboot".to_string(),
            COMMAND.replace("https:", "http:"),
            COMMAND.replace("com/", "com.example/"),
            COMMAND.replace("/certificateprovisioning/", "/other/"),
            COMMAND.replace("b-_", "b' ; reboot '"),
            COMMAND.replace("b-_", "b\r\nHost: example"),
            COMMAND.replace("-H \"Host", "-o /tmp/x \"Host"),
            COMMAND.replace(" 0\"", " 0\r\n\""),
        ] {
            assert_eq!(Question::read(&other), None, "{other}");
        }
    }

    #[test]
    fn an_answer_in_pieces_arrives_whole() {
        let made = rcgen::generate_simple_self_signed([HOST.to_string()]).unwrap();
        let mut roots = RootCertStore::empty();
        roots.add(made.cert.der().clone()).unwrap();
        #[expect(deprecated, reason = "the same provider as above")]
        let provider = Arc::new(rustls::crypto::ring::default_provider());
        let key = PrivatePkcs8KeyDer::from(made.signing_key.serialize_der());
        let config = ServerConfig::builder_with_provider(provider)
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![made.cert.der().clone()], key.into())
            .unwrap();
        let door = TcpListener::bind("127.0.0.1:0").unwrap();
        let address = door.local_addr().unwrap();
        let server = std::thread::spawn(move || {
            let session = ServerConnection::new(Arc::new(config)).unwrap();
            let mut wire = StreamOwned::new(session, door.accept().unwrap().0);
            let mut head = Vec::new();
            let mut one = [0];
            while !head.ends_with(b"\r\n\r\n") {
                wire.read_exact(&mut one).unwrap();
                head.push(one[0]);
            }
            let answer = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n4\r\n{\"a\"\r\n4\r\n: 1}\r\n0\r\n\r\n";
            wire.write_all(answer).unwrap();
            wire.conn.send_close_notify();
            wire.flush().unwrap();
            String::from_utf8(head).unwrap()
        });
        let question = Question::read(COMMAND).unwrap();
        assert_eq!(question.ask(address, roots).unwrap(), b"{\"a\": 1}");
        assert_eq!(
            server.join().unwrap(),
            "POST /certificateprovisioning/v1/create?key=a&signedRequest=b-_ HTTP/1.1\r\n\
             Host: www.googleapis.com\r\nContent-Length: 0\r\nConnection: close\r\n\r\n"
        );
        // Nobody else can answer for this name.
        assert!(question.ask(address, RootCertStore::empty()).is_err());
    }

    #[test]
    fn the_program_reads_the_answer_to_its_end() {
        let answer = vec![7; usize::try_from(MOST).unwrap()];
        let file = hand_over(&answer).unwrap();
        let mut read = vec![0_u8; answer.len() + 1];
        // SAFETY: the room is as large as the call hears.
        let count = unsafe { libc::fread(read.as_mut_ptr().cast(), 1, read.len(), file) };
        assert_eq!(&read[..count], answer);
        // SAFETY: the test is done with it.
        assert_eq!(unsafe { pclose(file) }, 0);
        // SAFETY: both are texts with a 0 at the end.
        assert!(unsafe { popen(c"reboot".as_ptr(), c"r".as_ptr()) }.is_null());
    }
}
