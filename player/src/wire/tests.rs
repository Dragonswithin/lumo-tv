// SPDX-License-Identifier: GPL-2.0-or-later
use super::*;
use rustls::{CipherSuite, ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer};
use std::io::BufRead;
use std::net::TcpListener;
use std::thread;

#[test]
fn the_tv_keyboard_can_capitalize_the_first_letter_of_a_url() {
    assert_eq!(
        Origin::read("Https://Example.ORG/Films", JELLYFIN)
            .unwrap()
            .address(),
        "https://example.org:443/Films"
    );
    assert_eq!(
        Origin::read("HTTP://192.168.1.1:8096", JELLYFIN)
            .unwrap()
            .address(),
        "http://192.168.1.1:8096"
    );
    assert!(Origin::read("https:/例", JELLYFIN).is_err());
}

#[test]
fn one_server_and_one_base_path() {
    let home = Origin::read("192.168.2.3", JELLYFIN).unwrap();
    assert_eq!(home.address(), "http://192.168.2.3:8096");
    let proxy = Origin::read("https://[fd00::1]/jellyfin/", JELLYFIN).unwrap();
    assert_eq!(proxy.address(), "https://[fd00::1]:443/jellyfin");
    for path in ["/Items?ID=1", "/jellyfin/Items?ID=1"] {
        assert_eq!(proxy.path(path).unwrap(), "/jellyfin/Items?ID=1");
    }
    for path in [
        "https://other/",
        "//other",
        "/a/../b",
        "/a/%2e%2e",
        "/a\\b",
        "/x\r\nbad",
        "/#bad",
    ] {
        assert!(proxy.path(path).is_err(), "{path}");
    }
    for name in [
        "",
        ":0",
        "http://host:0",
        "user@host",
        "file:///name",
        "[::ffff:1.1.1.1]",
        "host:65536",
        "http://1.1.1.1",
        "http://169.254.10.1",
        "site/%20",
        "site/x/../y",
        "site?x#1",
        "http://0.0.0.0",
        "http://[::]",
    ] {
        assert!(Origin::read(name, JELLYFIN).is_err(), "{name}");
    }
    assert!(
        Client::new(
            "https://example.org",
            "id",
            Arc::new(RootCertStore::empty())
        )
        .is_err()
    );
    let local = Client::new("127.0.0.1", "id", Arc::new(RootCertStore::empty())).unwrap();
    assert!(local.clone().signed("token\r\n").is_err());
    assert!(
        local
            .clone()
            .signed("local")
            .unwrap()
            .signed("other")
            .is_err()
    );
    assert!(matches!(local.json("/",None,Instant::now()),Err(e) if e.kind()==ErrorKind::TimedOut));
}

fn parse(text: &str, at: Option<u64>) -> Result<Vec<u8>> {
    let mut data = Vec::new();
    let mut source = response(BufReader::with_capacity(1, text.as_bytes()), at)?;
    source.read_to_end(&mut data)?;
    Ok(data)
}

#[test]
fn framing_has_one_end_even_across_packet_boundaries() {
    let read = |text: &str| parse(&format!("HTTP/1.1 200 OK\r\n{text}"), None);
    assert_eq!(read("Content-Length: 3\r\n\r\nabcXYZ").unwrap(), b"abc");
    assert_eq!(read("\r\nabc").unwrap(), b"abc");
    assert_eq!(
        read("Transfer-Encoding: Chunked\r\n\r\n1;note\r\na\r\n2\r\nbc\r\n0\r\nOther: ok\r\n\r\n")
            .unwrap(),
        b"abc"
    );
    for bad in [
        "Content-Length: 5\r\n\r\nabc",
        "Content-Length: 0\r\nContent-length: 1\r\n\r\na",
        "Transfer-Encoding: chunked\r\nContent-Length: 0\r\n\r\n0\r\n\r\n",
        "Content-Encoding: gzip\r\n\r\n",
        "Content-Range: bytes 0-2/3\r\n\r\nabc",
        "Transfer-Encoding: chunked\r\n\r\n2\r\nabc\r\n0\r\n\r\n",
        "Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n",
        "Transfer-Encoding: chunked\r\n\r\n+1\r\na\r\n0\r\n\r\n",
        "Transfer-Encoding: chunked\r\n\r\n0\r\n",
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
    assert!(read(&format!("Field: {}\r\n\r\n", "x".repeat(16384))).is_err());
    let away = "HTTP/1.1 302 Found\r\nLocation: http://other/\r\n\r\n";
    let error = parse(away, None).unwrap_err();
    assert_eq!(error.kind(), ErrorKind::InvalidData);
    assert_eq!(Moved::of(&error).as_deref(), Some("http://other/"));
    assert_eq!(parse("HTTP/1.1 204 OK\r\n\r\n", None).unwrap(), b"");
}

#[test]
fn ranges_have_to_be_exact_and_can_exceed_four_gib() {
    let reply = |range: &str| {
        parse(
            &format!(
                "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {range}\r\nContent-Length: 2\r\n\r\nxy"
            ),
            Some(5_000_000_000),
        )
    };
    assert_eq!(reply("5000000000-5000000001/5000000002").unwrap(), b"xy");
    for range in [
        "0-1/2",
        "5000000000-5000000001/5000000003",
        "5000000000-5000000000/5000000001",
        "5000000000-18446744073709551615/0",
    ] {
        assert!(reply(range).is_err(), "{range}");
    }
}

fn head(r: impl Read) -> String {
    let mut lines = BufReader::new(r).lines().map(|line| line.unwrap());
    let mut text = String::new();
    for line in lines.by_ref() {
        if line.is_empty() {
            break;
        }
        text.push_str(&line);
        text.push('\n');
    }
    text
}

#[test]
fn seeking_checks_the_version_again() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::new(
        &listener.local_addr().unwrap().to_string(),
        "id",
        Arc::new(RootCertStore::empty()),
    )
    .unwrap();
    let child = thread::spawn(move || {
        for (offset, tag) in [(0, "one"), (4, "one"), (1, "two")] {
            let (mut stream, _) = listener.accept().unwrap();
            let request = head(&stream);
            assert!(request.contains(&format!("Range: bytes={offset}-")));
            let bytes = &"abcdef"[offset..];
            write!(stream,"HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {offset}-5/6\r\nContent-Length: {}\r\nETag: \"{tag}\"\r\n\r\n{bytes}",bytes.len()).unwrap();
        }
    });
    let f = client.file("/file", Instant::now() + PATIENCE).unwrap();
    let mut out = [0; 2];
    let deadline = Instant::now() + PATIENCE;
    let mut f = f
        .index(deadline, |mut f, length| {
            assert_eq!(length, 6);
            assert_eq!(*f.reading_index.upgrade().unwrap(), deadline);
            f.read_exact(&mut out)?;
            assert_eq!(&out, b"ab");
            Ok(f)
        })
        .unwrap();
    assert!(f.reading_index.upgrade().is_none());
    assert_eq!(f.seek(SeekFrom::End(-2)).unwrap(), 4);
    f.read_exact(&mut out).unwrap();
    assert_eq!(&out, b"ef");
    assert_eq!(f.read(&mut out).unwrap(), 0);
    assert!(f.seek(SeekFrom::Current(-7)).is_err());
    f.seek(SeekFrom::Start(1)).unwrap();
    assert_eq!(f.read(&mut out).unwrap_err().kind(), ErrorKind::InvalidData);
    child.join().unwrap();
    // Even a new range may not extend the caller's budget.
    assert_eq!(
        f.index(Instant::now(), |mut f, _| {
            assert_eq!(f.read(&mut out).unwrap_err().kind(), ErrorKind::TimedOut);
            Ok(())
        })
        .unwrap_err()
        .kind(),
        ErrorKind::TimedOut
    );
}

#[test]
fn https_requires_the_named_server_and_a_public_root() {
    let server = rcgen::generate_simple_self_signed(["localhost".to_string()]).unwrap();
    let key = PrivatePkcs8KeyDer::from(server.signing_key.serialize_der());
    let cert = server.cert.der().clone();
    let mut roots = RootCertStore::empty();
    roots.add(cert.clone()).unwrap();
    let config = Arc::new(
        ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key.into())
            .unwrap(),
    );
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let addr = listener.local_addr().unwrap();
    let child = thread::spawn(move || {
        for success in [false, true] {
            let (net, _) = listener.accept().unwrap();
            let mut stream = StreamOwned::new(ServerConnection::new(config.clone()).unwrap(), net);
            if !success {
                assert!(stream.read(&mut [0; 1]).is_err());
                continue;
            }
            stream.sock.set_nodelay(true).unwrap();
            for path in ["info", "cover"] {
                let request = head(&mut stream);
                // This server takes the first cipher of the client, as most do.
                let suite = stream.conn.negotiated_cipher_suite().unwrap().suite();
                assert_eq!(suite, CipherSuite::TLS13_CHACHA20_POLY1305_SHA256);
                assert!(request.starts_with(&format!("GET /jellyfin/{path} HTTP/1.1")));
                stream
                    .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 4\r\n\r\ntrue")
                    .unwrap();
                stream.flush().unwrap();
            }
        }
    });
    let roots = Arc::new(roots);
    let wrong = Client::new(&format!("https://{addr}"), "id", roots.clone()).unwrap();
    assert!(
        wrong
            .json("/info", None, Instant::now() + PATIENCE)
            .is_err()
    );
    let right = Client::new(
        &format!("https://localhost:{}/jellyfin", addr.port()),
        "id",
        roots,
    )
    .unwrap();
    let start = Instant::now();
    assert_eq!(
        right.json("/info", None, start + PATIENCE).unwrap(),
        Value::Bool(true)
    );
    let first = start.elapsed();
    let start = Instant::now();
    assert_eq!(
        right.clone().data("/cover", start + PATIENCE).unwrap(),
        b"true"
    );
    eprintln!("loopback TLS new {first:?}, kept {:?}", start.elapsed());
    child.join().unwrap();
}

// Close the first response after 100,000 bytes. The next GET
// must start at the first byte the caller did not receive.
fn cut_file(tag: &str, second: Vec<u8>) -> (File, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::new(
        &listener.local_addr().unwrap().to_string(),
        "id",
        Arc::new(RootCertStore::empty()),
    )
    .unwrap();
    let first = format!(
        "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 0-999999/1000000\r\nContent-Length: 1000000\r\n{tag}\r\n"
    );
    let child = thread::spawn(move || {
        let (mut first_stream, _) = listener.accept().unwrap();
        assert!(head(&first_stream).contains("Range: bytes=0-\n"));
        first_stream.write_all(first.as_bytes()).unwrap();
        first_stream.write_all(&vec![1; 100_000]).unwrap();
        drop(first_stream);
        let (mut next, _) = listener.accept().unwrap();
        drop(listener);
        assert!(head(&next).contains("Range: bytes=100000-\n"));
        next.write_all(&second).unwrap();
    });
    (
        client.file("/file", Instant::now() + PATIENCE).unwrap(),
        child,
    )
}

#[test]
fn reconnect_at_the_first_missing_byte_under_the_original_deadline() {
    for tag in ["", "ETag: \"same\"\r\n"] {
        let mut second = format!("HTTP/1.1 206 Partial Content\r\nContent-Range: bytes 100000-999999/1000000\r\nContent-Length: 900000\r\n{tag}\r\n").into_bytes();
        second.extend((0..900_000).map(|i| (i % 251) as u8));
        let (file, child) = cut_file(tag, second);
        let deadline = Instant::now() + Duration::from_secs(4);
        file.index(deadline, |mut f, length| {
            let mut bytes = Vec::new();
            f.read_to_end(&mut bytes)?;
            assert_eq!(bytes.len() as u64, length);
            assert!(bytes[..100_000].iter().all(|&b| b == 1));
            assert!(
                bytes[100_000..]
                    .iter()
                    .enumerate()
                    .all(|(i, &b)| b == (i % 251) as u8)
            );
            assert_eq!(
                f.stream.as_mut().unwrap().0.reader.get_mut().socket().until,
                deadline
            );
            Ok(())
        })
        .unwrap();
        child.join().unwrap();
    }
}

#[test]
fn reconnect_rechecks_the_range_identity_and_stops_after_one_retry() {
    let same = "ETag: \"same\"\r\n";
    for (range, bytes, tag, expected) in [
        (
            "100000-999999/1000000",
            900000,
            same,
            ErrorKind::UnexpectedEof,
        ),
        (
            "100000-999999/1000000",
            900000,
            "ETag: \"new\"\r\n",
            ErrorKind::InvalidData,
        ),
        ("100000-999999/1000000", 900000, "", ErrorKind::InvalidData),
        ("100000-999998/999999", 899999, same, ErrorKind::InvalidData),
        (
            "100001-999999/1000000",
            899999,
            same,
            ErrorKind::InvalidData,
        ),
    ] {
        let answer = format!(
            "HTTP/1.1 206 Partial Content\r\nContent-Range: bytes {range}\r\nContent-Length: {bytes}\r\n{tag}\r\n"
        );
        let (mut file, child) = cut_file(same, answer.into_bytes());
        let mut bytes = Vec::new();
        assert_eq!(file.read_to_end(&mut bytes).unwrap_err().kind(), expected);
        assert_eq!(file.at, 100_000);
        assert_eq!(bytes.len(), 100_000);
        assert!(file.stream.is_none());
        child.join().unwrap();
    }
    let (mut file, child) = cut_file(
        same,
        b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n".to_vec(),
    );
    let mut input = Vec::new();
    assert_eq!(
        file.read_to_end(&mut input).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(input.len(), 100_000);
    child.join().unwrap();
}

#[test]
fn a_lost_delivery_is_distinct_from_bad_http_and_clean_ends() {
    for (headers, dropped) in [
        ("Content-Length: 6\r\n\r\nabc", Some(true)),
        ("Transfer-Encoding: chunked\r\n\r\n7\r\nabc", Some(true)),
        ("Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n", Some(true)),
        (
            "Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n1",
            Some(true),
        ),
        (
            "Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n?\r\n",
            Some(false),
        ),
        (
            "Transfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n0\r\n\r\n",
            None,
        ),
        ("Content-Length: 3\r\n\r\nabc", None),
        ("\r\nabc", None),
    ] {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let client = Client::new(
            &listener.local_addr().unwrap().to_string(),
            "id",
            Arc::new(RootCertStore::empty()),
        )
        .unwrap();
        let server = thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            assert!(!head(&stream).contains("Range:"));
            write!(stream, "HTTP/1.1 200 OK\r\n{headers}").unwrap();
        });
        let mut stream = client.stream("/film", Instant::now() + PATIENCE).unwrap();
        let mut bytes = Vec::new();
        let result = stream.read_to_end(&mut bytes);
        server.join().unwrap();
        assert_eq!(bytes, b"abc");
        assert_eq!(
            result
                .err()
                .map(|e| e.get_ref().is_some_and(|e| e.is::<StreamLost>())),
            dropped
        );
    }
}

#[test]
fn a_letter_in_another_encoding_does_not_cost_all_subtitles() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let address = listener.local_addr().unwrap().to_string();
    let client = Client::new(&address, "id", Arc::new(RootCertStore::empty())).unwrap();
    let child = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        head(&stream);
        let text = b"1\n00:00:01,000 --> 00:00:02,000\ncaf\xe9\n\n2\n00:00:03,000 --> 00:00:04,000\nlast\n";
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\n\r\n",
            text.len()
        )
        .unwrap();
        stream.write_all(text).unwrap();
    });
    let text = client
        .text("/Stream.srt", Instant::now() + PATIENCE)
        .unwrap();
    child.join().unwrap();
    let subtitles = crate::subtitles::Subtitles::read(&text);
    let at = |seconds| subtitles.at(Duration::from_secs(seconds)).0;
    assert_eq!(at(1), ["caf\u{fffd}"]);
    assert_eq!(at(3), ["last"]);
}

#[test]
fn a_neighbor_has_another_port_on_the_same_computer() {
    for (one, other) in [
        ("http://192.168.1.4:8096", Some("192.168.1.4:4533")),
        ("http://media.lan/jellyfin", Some("media.lan:4533")),
        ("http://[fd00::1]:8096", Some("[fd00::1]:4533")),
        ("https://films.example.org", None),
    ] {
        assert_eq!(neighbor(one, 4533).as_deref(), other);
    }
}

#[test]
fn a_rejected_question_is_no_refusal_of_the_person() {
    let read = |status: &str| {
        let text = format!("HTTP/1.1 {status}\r\nContent-Length: 0\r\n\r\n");
        parse(&text, None).map_err(|e| (e.kind(), Denial::of(&e)))
    };
    assert!(read("201 Created").is_ok());
    let rejected = Err((ErrorKind::InvalidData, Some(Denial::Rejected)));
    assert_eq!(read("400 Bad Request"), rejected);
    let refused = Err((ErrorKind::PermissionDenied, Some(Denial::Unauthorized)));
    assert_eq!(read("401 Unauthorized"), refused);
    let server = Err((ErrorKind::ConnectionAborted, Some(Denial::Server)));
    assert_eq!(read("500 Internal Server Error"), server);
    assert_eq!(read("503 Service Unavailable"), server);
}

#[test]
fn only_a_stale_read_gets_one_fresh_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::new(
        &listener.local_addr().unwrap().to_string(),
        "id",
        Arc::new(RootCertStore::empty()),
    )
    .unwrap();
    let child = thread::spawn(move || {
        let ok = b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n2\r\nok\r\n0\r\n\r\n";
        let (mut old, _) = listener.accept().unwrap();
        assert!(head(&old).starts_with("GET /one "));
        old.write_all(ok).unwrap();
        // Closed after the reply, despite HTTP/1.1 and full framing.
        drop(old);
        let (mut new, _) = listener.accept().unwrap();
        assert!(head(&new).starts_with("GET /two "));
        new.write_all(ok).unwrap();
        assert!(head(&new).starts_with("GET /refused "));
        new.write_all(b"HTTP/1.1 403 Forbidden\r\nContent-Length: 0\r\n\r\n")
            .unwrap();
        let (mut next, _) = listener.accept().unwrap();
        assert!(head(&next).starts_with("GET /last "));
        next.write_all(ok).unwrap();
        let (reported, _) = listener.accept().unwrap();
        assert!(head(&reported).starts_with("GET /report "));
        drop(reported);
        // A report gets its own connection. Closing the visit closes
        // the retained read socket even with a client clone alive.
        next.set_read_timeout(Some(Duration::from_secs(2))).unwrap();
        assert_eq!(next.read(&mut [0]).unwrap(), 0);
    });
    let until = Instant::now() + PATIENCE;
    for path in ["/one", "/two"] {
        assert_eq!(client.data(path, until).unwrap(), b"ok");
    }
    assert_eq!(
        client.data("/refused", until).unwrap_err().kind(),
        ErrorKind::PermissionDenied
    );
    assert_eq!(client.data("/last", until).unwrap(), b"ok");
    assert!(client.report::<Value>("/report", until).is_err());
    client.clone().close_idle();
    child.join().unwrap();
}

#[test]
#[ignore = "wait for the actual 30-second idle timer"]
fn even_a_quiet_visit_releases_the_idle_connection() {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    let client = Client::new(
        &listener.local_addr().unwrap().to_string(),
        "id",
        Arc::new(RootCertStore::empty()),
    )
    .unwrap();
    let child = thread::spawn(move || {
        let (mut stream, _) = listener.accept().unwrap();
        let _ = head(&stream);
        stream
            .set_read_timeout(Some(Duration::from_secs(35)))
            .unwrap();
        let start = Instant::now();
        stream
            .write_all(b"HTTP/1.1 200 OK\r\nContent-Length: 2\r\n\r\nok")
            .unwrap();
        assert_eq!(stream.read(&mut [0]).unwrap(), 0);
        assert!(start.elapsed() >= Duration::from_secs(30));
    });
    assert_eq!(
        client.data("/list", Instant::now() + PATIENCE).unwrap(),
        b"ok"
    );
    child.join().unwrap();
}
