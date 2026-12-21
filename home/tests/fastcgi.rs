// SPDX-License-Identifier: GPL-2.0-or-later
use lumo_home::fastcgi::{Outcome, Request};

fn record(kind: u8, body: &[u8]) -> Vec<u8> {
    let [high, low] = u16::try_from(body.len()).unwrap().to_be_bytes();
    [&[1, kind, 1, 2, high, low, 3, 0], body, &[0; 3]].concat()
}

fn message(params: &[u8], body: &[u8]) -> Vec<u8> {
    let (a, b) = params.split_at(params.len() / 2);
    [
        record(1, &[0, 1, 0, 0, 0, 0, 0, 0]),
        record(4, a),
        record(4, b),
        record(4, &[]),
        record(5, body),
        record(5, &[]),
    ]
    .concat()
}

#[test]
fn fragmented_input_and_complete_response() {
    let data = message(b"\x0e\x03REQUEST_METHODPUT\x0e\x01CONTENT_LENGTH2", b"{}");
    for (outcome, status, result) in [
        (Outcome::Accepted, "200 OK", "SUCCESS"),
        (Outcome::Refused, "403 Forbidden", "BLOCKED"),
        (Outcome::Unsupported, "400 Bad Request", "FAILURE"),
        (Outcome::Unavailable, "503 Service Unavailable", "BUSY"),
    ] {
        let req = Request::read(&mut &data[..]).unwrap();
        assert_eq!(req.field("REQUEST_METHOD"), Some(&b"PUT"[..]));
        assert_eq!(req.body(), b"{}");
        let mut buf = Vec::new();
        req.reply(&mut buf, outcome).unwrap();
        assert_eq!(&buf[..4], &[1, 6, 1, 2]);
        let n = usize::from(u16::from_be_bytes([buf[4], buf[5]]));
        let (header, body) = std::str::from_utf8(&buf[8..8 + n])
            .unwrap()
            .split_once("\r\n\r\n")
            .unwrap();
        assert!(header.starts_with(&format!("Status: {status}\r\n")));
        assert!(header.contains(&format!("Content-Length: {}", body.len())));
        assert_eq!(
            serde_json::from_str::<serde_json::Value>(body).unwrap()["STATUS"]["RESULT"],
            result
        );
        assert_eq!(&buf[n + 8..n + 16], &[1, 6, 1, 2, 0, 0, 0, 0]);
        assert_eq!(&buf[n + 16..n + 24], &[1, 3, 1, 2, 0, 8, 0, 0]);
        assert_eq!(&buf[n + 24..], &[0; 8]);
    }
}

#[test]
fn long_field_sizes_and_empty_values_survive_record_boundaries() {
    let mut p = b"\x01\x80\x00\x00\x80X".to_vec();
    p.extend_from_slice(&[b'x'; 128]);
    p.extend_from_slice(b"\x01\x00Y");
    let request = Request::read(&mut message(&p, b"").as_slice()).unwrap();
    assert_eq!(request.field("X"), Some(&[b'x'; 128][..]));
    assert_eq!(request.field("Y"), Some(&[][..]));
    assert!(request.body().is_empty());
}

#[test]
fn readbacks_have_exact_length_and_no_request_metadata() {
    use serde_json::{Value, json};
    let wire = message(b"\x09\x04HTTP_AUTHtest", b"");
    let leaf = json!({"STATUS":{"RESULT":"SUCCESS"},
        "ITEMS":[{"CNAME":"current_input","VALUE":"HDMI-4","HASHVAL":192}]});
    let mut out = Vec::new();
    Request::read(&mut wire.as_slice())
        .unwrap()
        .reply_readback(&mut out, &leaf)
        .unwrap();
    let n = usize::from(u16::from_be_bytes([out[4], out[5]]));
    let (head, body) = std::str::from_utf8(&out[8..8 + n])
        .unwrap()
        .split_once("\r\n\r\n")
        .unwrap();
    assert!(head.starts_with("Status: 200 OK\r\n"));
    assert!(head.contains(&format!("Content-Length: {}", body.len())));
    assert!(head.contains("Cache-Control: no-store"));
    assert!(!head.contains("HTTP_AUTH"));
    assert_eq!(serde_json::from_str::<Value>(body).unwrap(), leaf);
    assert_eq!(&out[n + 8..n + 16], &[1, 6, 1, 2, 0, 0, 0, 0]);
    for bad in [
        Value::Null,
        json!({"STATUS":{"RESULT":"SUCCESS"},"ITEMS":[]}),
        json!({"STATUS":{"RESULT":"SUCCESS"},"ITEMS":[{"CNAME":"x","VALUE":"a".repeat(32768)}]}),
        json!({"STATUS":{"RESULT":"FAILURE"},"ITEMS":[{"CNAME":"x","VALUE":1}]}),
        json!({"STATUS":{"RESULT":"SUCCESS"},"ITEMS":[{"CNAME":"x","VALUE":1}],"unexpected":true}),
    ] {
        let mut buf = Vec::new();
        assert!(
            Request::read(&mut wire.as_slice())
                .unwrap()
                .reply_readback(&mut buf, &bad)
                .is_err()
        );
        assert!(buf.is_empty());
    }
}

#[test]
fn bad_framing_does_not_issue_an_action() {
    let bytes = message(b"\x0e\x01CONTENT_LENGTH2", b"{}");
    for end in 0..bytes.len() {
        assert!(Request::read(&mut &bytes[..end]).is_err());
    }
    let mut unrelated = bytes;
    unrelated[22] = 7;
    for data in [
        unrelated,
        message(b"\x01\x01X1\x01\x01X2", b""),
        message(b"\x0e\x01CONTENT_LENGTH3", b"{}"),
        message(b"\x01\x01X1", b"{}"),
        message(b"\x01\x01X1", &[0; 4097]),
    ] {
        assert!(Request::read(&mut data.as_slice()).is_err());
    }
}
