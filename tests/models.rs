use doc_archive::classify::list_models;
use std::{
    io::{BufRead, BufReader, ErrorKind, Write},
    net::TcpListener,
    thread,
    time::Duration,
};

const KEY: &str = "local-mock-only";

// Keep redirects on the same loopback listener so an unexpected follow-up
// request is visible. Invalid settings must fail before opening a socket.
fn probe(
    suffix: &str,
    key: &str,
    status: &str,
    body: &str,
    expected_requests: usize,
) -> Result<Vec<String>, &'static str> {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let base = format!("http://{}", listener.local_addr().unwrap());
    thread::scope(|scope| {
        let client = scope.spawn(|| list_models(&format!("{base}{suffix}"), key));
        let mut count = 0;
        while !client.is_finished() {
            let mut stream = match listener.accept() {
                Ok((stream, _)) => stream,
                Err(e) if e.kind() == ErrorKind::WouldBlock => {
                    thread::sleep(Duration::from_millis(2));
                    continue;
                }
                Err(e) => panic!("{e}"),
            };
            count += 1;
            assert!(
                count <= expected_requests,
                "unexpected request for {suffix}"
            );
            stream.set_nonblocking(false).unwrap();
            stream
                .set_read_timeout(Some(Duration::from_secs(3)))
                .unwrap();
            let mut lines = BufReader::new(&stream).lines().map(Result::unwrap);
            assert_eq!(lines.next().unwrap(), "GET /v1/models HTTP/1.1");
            let auth: Vec<_> = lines
                .take_while(|line| !line.is_empty())
                .filter_map(|line| {
                    let (name, value) = line.split_once(':')?;
                    name.eq_ignore_ascii_case("authorization")
                        .then(|| value.trim().to_owned())
                })
                .collect();
            if key.is_empty() {
                assert!(auth.is_empty());
            } else {
                assert_eq!(auth, [format!("Bearer {key}")]);
            }
            let location = if status.starts_with('3') {
                format!("Location: {base}/redirect\r\n")
            } else {
                String::new()
            };
            write!(stream, "HTTP/1.1 {status}\r\n{location}Content-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}", body.len()).unwrap();
        }
        assert_eq!(count, expected_requests);
        client.join().unwrap()
    })
}

#[test]
fn accepts_base_and_complete_urls_with_optional_bearer() {
    let payload =
        r#"{"data":[{"id":"zeta"},{"id":"alpha"},null,{"id":42},{"id":""},{"id":"alpha"},{}]}"#;
    for (suffix, key) in [
        ("/v1", KEY),
        ("/v1/", ""),
        ("/v1/chat/completions", KEY),
        ("/v1/models", ""),
    ] {
        assert_eq!(
            probe(suffix, key, "200 OK", payload, 1).unwrap(),
            ["alpha", "zeta"]
        );
    }
}

#[test]
fn no_models_or_malformed_json_is_an_error() {
    for payload in [
        r#"{"data":[]}"#,
        r#"{"data":[{},null,{"id":false}]}"#,
        r#"{"data":{}}"#,
        "not json",
    ] {
        assert!(probe("/v1", "", "200 OK", payload, 1).is_err());
    }
}

#[test]
fn rejects_redirects_and_never_echoes_response_details_or_credentials() {
    let body =
        format!(r#"{{"error":"internal-mock-detail {KEY}","data":[{{"id":"echo-{KEY}"}}]}}"#);
    assert!(probe("/v1", KEY, "200 OK", &body, 1).is_err());
    for status in ["401 Unauthorized", "404 Not Found", "302 Found"] {
        let error = probe("/v1", KEY, status, &body, 1).unwrap_err();
        assert!(!error.contains(KEY) && !error.contains("internal-mock-detail"));
    }
}

#[test]
fn rejects_bad_addresses_and_header_injection_before_sending() {
    for address in ["", "invalid-url", "file:///tmp/models"] {
        assert!(list_models(address, KEY).is_err());
    }
    for (suffix, key) in [
        ("/v1?debug=1", KEY),
        ("/v1#fragment", KEY),
        ("/v1", "bad\r\nX-Injected: value"),
    ] {
        assert!(probe(suffix, key, "200 OK", r#"{"data":[{"id":"test"}]}"#, 0).is_err());
    }
}
