use mumei_core::ffi::{crypto::*, file::*, http::*, http_server::*, json::*};
use std::{
    ffi::{c_char, CStr, CString},
    io::{BufRead, BufReader, ErrorKind, Read, Write},
    net::{Shutdown, TcpListener, TcpStream},
    thread,
    time::{Duration, Instant},
};

const UNREGISTERED: [i64; 5] = [-1, i64::MIN, 0, 999_999, i64::MAX];
const TIMEOUT: Duration = Duration::from_secs(5);

#[track_caller]
fn assert_ffi_string(ptr: *const c_char, expected: &CStr) {
    assert!(!ptr.is_null());
    // Only called with FFI results documented as NUL-terminated copies.
    assert_eq!(unsafe { CStr::from_ptr(ptr) }, expected);
}

fn assert_missing_json(id: i64) {
    assert_ffi_string(json_stringify(id), c"null");
    assert_eq!(json_get(id, c"key".as_ptr()), 0);
    assert_eq!(json_get_int(id, c"key".as_ptr()), 0);
    assert_ffi_string(json_get_str(id, c"key".as_ptr()), c"");
    assert_eq!(json_get_bool(id, c"key".as_ptr()), 0);
    assert_eq!(json_array_len(id), 0);
    assert_eq!(json_array_get(id, 0), 0);
    assert_eq!(json_is_null(id), 1);
    assert_eq!(json_is_object(id), 0);
    assert_eq!(json_is_array(id), 0);
    assert_eq!(json_object_set(id, c"key".as_ptr(), 0), 0);
    assert_eq!(json_array_push(id, 0), 0);
    assert_eq!(json_free(id), 0);
}

#[test]
fn json_unregistered_handles_return_documented_defaults() {
    let object = json_object_new();
    let array = json_array_new();
    assert!(object > 0 && array > 0);
    assert_eq!(json_is_object(object), 1);
    assert_eq!(json_is_array(array), 1);
    assert_eq!(json_array_len(array), 0);
    assert_eq!(json_get(object, c"key".as_ptr()), 0);
    for (index, id) in UNREGISTERED.into_iter().enumerate() {
        assert_missing_json(id);
        assert_eq!(json_object_set(object, c"key".as_ptr(), id), object);
        assert_ffi_string(json_stringify(object), c"{\"key\":null}");
        assert_eq!(json_array_push(array, id), array);
        let child = json_array_get(array, index as i64);
        assert!(child > 0);
        assert_eq!(json_is_null(child), 1);
        assert_eq!(json_free(child), 1);
    }
    assert_eq!(json_array_get(array, -1), 0);
    assert_eq!(json_array_get(array, UNREGISTERED.len() as i64), 0);
    assert_eq!(json_free(object), 1);
    assert_eq!(json_free(array), 1);
}

#[test]
fn json_children_own_their_values_and_freed_handles_stay_unregistered() {
    assert_eq!(json_parse(c"{".as_ptr()), 0);
    let object = json_parse(c"{\"number\":5,\"text\":\"sample\",\"flag\":true}".as_ptr());
    assert!(object > 0);
    assert_eq!(json_get_int(object, c"number".as_ptr()), 5);
    assert_ffi_string(json_get_str(object, c"text".as_ptr()), c"sample");
    assert_eq!(json_get_bool(object, c"flag".as_ptr()), 1);
    let child = json_get(object, c"text".as_ptr());
    assert!(child > 0);
    assert_eq!(json_free(object), 1);
    assert_missing_json(object);
    assert_ffi_string(json_stringify(child), c"\"sample\"");

    let array = json_array_new();
    assert!(array > 0);
    assert_ne!(array, object);
    let values = [
        json_from_int(5),
        json_from_str(c"sample".as_ptr()),
        json_from_bool(1),
    ];
    for id in values {
        assert!(id > 0);
        assert_eq!(json_array_push(array, id), array);
        assert_eq!(json_free(id), 1);
    }
    assert_eq!(json_array_len(array), 3);
    assert_ffi_string(json_stringify(array), c"[5,\"sample\",true]");
    assert_missing_json(object);
    assert_eq!(json_free(child), 1);
    assert_eq!(json_free(array), 1);
}

fn assert_missing_string(id: i64, live: i64) {
    assert_eq!(mumei_str_clone(id), None);
    assert!(mumei_str_get(id).is_null());
    assert_eq!(mumei_str_free(id), 0);
    assert_eq!(string_free(id), 0);
    assert_eq!(file_read(id), 0);
    assert_eq!(file_write(id, live), 0);
    assert_eq!(file_write(live, id), 0);
    assert_eq!(file_exists(id), 0);
    assert_eq!(file_delete(id), 0);
    assert_eq!(crypto_sha256(id), 0);
    assert_eq!(crypto_hash_eq(id, live), 0);
    assert_eq!(crypto_hash_eq(live, id), 0);
    assert_eq!(crypto_hmac_sha256(id, live), 0);
    assert_eq!(crypto_hmac_sha256(live, id), 0);
    assert_eq!(crypto_verify_signature(id, live, live), 0);
    assert_eq!(crypto_verify_signature(live, id, live), 0);
    assert_eq!(crypto_verify_signature(live, live, id), 0);
}

#[test]
fn managed_strings_and_file_operations_follow_the_handle_lifecycle() {
    let dir = tempfile::tempdir().unwrap();
    let filename = dir.path().join("fixture.txt");
    let path_string = CString::new(filename.to_str().unwrap()).unwrap();
    let path = mumei_str_alloc(path_string.as_ptr());
    let content = mumei_str_alloc(c"fixture contents".as_ptr());
    assert!(path > 0 && content > 0);
    assert_eq!(file_exists(path), 0);
    assert_eq!(file_read(path), 0);
    assert_eq!(file_delete(path), 0);
    assert_eq!(file_write(path, content), 1);
    for id in UNREGISTERED {
        assert_missing_string(id, path);
    }
    assert_eq!(file_exists(path), 1);
    let read = file_read(path);
    assert!(read > 0);
    assert_eq!(mumei_str_clone(read).as_deref(), Some("fixture contents"));
    assert_ffi_string(mumei_str_get(read), c"fixture contents");
    assert_eq!(string_free(read), 1);
    assert_missing_string(read, path);

    let empty = mumei_str_alloc(c"".as_ptr());
    assert!(empty > 0);
    assert_ne!(empty, read);
    assert_eq!(mumei_str_clone(empty).as_deref(), Some(""));
    assert_ffi_string(mumei_str_get(empty), c"");
    assert_missing_string(read, path);
    for unsupported in [b"embedded\0nul".as_slice(), &[0xff]] {
        std::fs::write(&filename, unsupported).unwrap();
        assert_eq!(file_read(path), 0);
    }
    assert_eq!(file_delete(path), 1);
    assert_eq!(file_delete(path), 0);
    assert_eq!(mumei_str_free(empty), 1);
    assert_eq!(mumei_str_free(content), 1);
    assert_eq!(mumei_str_free(path), 1);
    assert!(mumei_str_get(path).is_null());
    assert_eq!(file_read(path), 0);
}

fn assert_missing_http(id: i64) {
    assert_eq!(http_status(id), 0);
    assert_ffi_string(http_body(id), c"");
    assert_eq!(http_body_json(id), 0);
    assert_ffi_string(http_header_get(id, c"x-fixture".as_ptr()), c"");
    assert_eq!(http_header_set(id, c"x-fixture".as_ptr(), c"v".as_ptr()), 0);
    assert_eq!(http_is_ok(id), 0);
    assert_eq!(http_is_error(id), 1);
    assert_eq!(http_free(id), 0);
}

fn response_fixture(body: &'static str) -> (CString, thread::JoinHandle<()>) {
    let listener = TcpListener::bind("127.0.0.1:0").unwrap();
    listener.set_nonblocking(true).unwrap();
    let url = CString::new(format!("http://{}/", listener.local_addr().unwrap())).unwrap();
    let worker = thread::spawn(move || {
        let deadline = Instant::now() + TIMEOUT;
        let mut stream = loop {
            match listener.accept() {
                Ok((stream, _)) => break stream,
                Err(err) if err.kind() == ErrorKind::WouldBlock && Instant::now() < deadline => {
                    thread::park_timeout(Duration::from_millis(5));
                }
                Err(err) => panic!("loopback fixture did not receive a request: {err}"),
            }
        };
        stream.set_read_timeout(Some(TIMEOUT)).unwrap();
        stream.set_write_timeout(Some(TIMEOUT)).unwrap();
        let mut reader = BufReader::new(&mut stream);
        loop {
            let mut line = String::new();
            assert_ne!(reader.read_line(&mut line).unwrap(), 0);
            if line == "\r\n" {
                break;
            }
        }
        write!(
            stream,
            "HTTP/1.1 200 OK\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        )
        .unwrap();
    });
    (url, worker)
}

#[test]
fn http_response_handles_return_defaults_before_and_after_allocation() {
    assert_eq!(http_get(c"".as_ptr()), 0);
    assert_eq!(http_post(c"".as_ptr(), c"".as_ptr()), 0);
    assert_eq!(http_put(c"".as_ptr(), c"".as_ptr()), 0);
    assert_eq!(http_delete(c"".as_ptr()), 0);
    for id in UNREGISTERED {
        assert_missing_http(id);
    }
    let (url, worker) = response_fixture("{\"ok\":true}");
    let response = http_get(url.as_ptr());
    worker.join().unwrap();
    assert!(response > 0);
    assert_eq!(http_status(response), 200);
    assert_eq!(http_is_ok(response), 1);
    assert_eq!(http_is_error(response), 0);
    assert_ffi_string(http_body(response), c"{\"ok\":true}");
    assert_eq!(
        http_header_set(response, c"x-fixture".as_ptr(), c"value".as_ptr()),
        response
    );
    assert_ffi_string(http_header_get(response, c"x-fixture".as_ptr()), c"value");
    let json = http_body_json(response);
    assert!(json > 0);
    assert_eq!(http_free(response), 1);
    assert_missing_http(response);
    assert_eq!(json_get_bool(json, c"ok".as_ptr()), 1);
    assert_eq!(json_free(json), 1);

    let (url, worker) = response_fixture("");
    let empty = http_get(url.as_ptr());
    worker.join().unwrap();
    assert!(empty > 0);
    assert_ne!(empty, response);
    assert_ffi_string(http_body(empty), c"");
    assert_eq!(http_body_json(empty), 0);
    assert_missing_http(response);
    assert_eq!(http_free(empty), 1);
}

fn assert_missing_server(id: i64) {
    assert_eq!(http_server_listen(id), 0);
    assert_eq!(http_server_accept(id), 0);
    assert_eq!(http_server_free(id), 0);
}

fn assert_missing_request(id: i64) {
    assert_ffi_string(http_request_path(id), c"");
    assert_ffi_string(http_request_method(id), c"");
    assert_eq!(http_server_respond(id, 200, c"".as_ptr()), 0);
    assert_eq!(http_request_free(id), 0);
}

#[test]
fn http_server_and_request_handles_follow_independent_lifecycles() {
    assert_eq!(http_server_bind(c"".as_ptr()), 0);
    for id in UNREGISTERED {
        assert_missing_server(id);
        assert_missing_request(id);
    }

    let (server, addr) = (0..5)
        .find_map(|_| {
            let reservation = TcpListener::bind("127.0.0.1:0").unwrap();
            let addr = reservation.local_addr().unwrap();
            let ffi_addr = CString::new(addr.to_string()).unwrap();
            // The FFI cannot report an ephemeral port; retry if another listener wins the bind.
            drop(reservation);
            let server = http_server_bind(ffi_addr.as_ptr());
            (server > 0).then_some((server, addr))
        })
        .expect("could not bind the loopback fixture");
    assert_eq!(http_server_listen(server), 1);
    let accept_request = || {
        let mut client = TcpStream::connect_timeout(&addr, TIMEOUT).unwrap();
        client.set_read_timeout(Some(TIMEOUT)).unwrap();
        client.set_write_timeout(Some(TIMEOUT)).unwrap();
        client
            .write_all(b"GET /fixture HTTP/1.1\r\nHost: localhost\r\n\r\n")
            .unwrap();
        client.shutdown(Shutdown::Write).unwrap();
        (http_server_accept(server), client)
    };
    let (request, client) = accept_request();
    assert!(request > 0);
    assert_ffi_string(http_request_path(request), c"/fixture");
    assert_ffi_string(http_request_method(request), c"GET");
    assert_eq!(http_server_respond(request, 200, c"ok".as_ptr()), 1);
    assert_eq!(http_server_respond(request, 200, c"".as_ptr()), 0);
    let mut reader = BufReader::new(client);
    let mut line = String::new();
    reader.read_line(&mut line).unwrap();
    assert_eq!(line, "HTTP/1.1 200 OK\r\n");
    loop {
        line.clear();
        assert_ne!(reader.read_line(&mut line).unwrap(), 0);
        if line == "\r\n" {
            break;
        }
    }
    let mut body = [0; 2];
    reader.read_exact(&mut body).unwrap();
    assert_eq!(&body, b"ok");
    assert_ffi_string(http_request_path(request), c"/fixture");
    assert_eq!(http_request_free(request), 1);
    assert_missing_request(request);

    let (new_request, _client) = accept_request();
    assert!(new_request > 0);
    assert_ne!(new_request, request);
    assert_missing_request(request);
    assert_eq!(http_server_free(server), 1);
    assert_missing_server(server);
    assert_ffi_string(http_request_path(new_request), c"/fixture");
    assert_eq!(http_request_free(new_request), 1);

    let new_server = http_server_bind(c"127.0.0.1:0".as_ptr());
    assert!(new_server > 0);
    assert_ne!(new_server, server);
    assert_missing_server(server);
    assert_eq!(http_server_free(new_server), 1);
}
