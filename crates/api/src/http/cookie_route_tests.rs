    use super::tests::*;

    /// Sends a raw (non-JSON) body, for Netscape cookie imports.
    async fn send_text(
        addr: std::net::SocketAddr,
        method: &str,
        path: &str,
        authorization: &str,
        body: &str,
        content_type: &str,
    ) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let mut stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {authorization}\r\nConnection: close\r\nContent-Type: {content_type}\r\nContent-Length: {}\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).await.unwrap();
        let mut buf = Vec::new();
        stream.read_to_end(&mut buf).await.unwrap();
        let text = String::from_utf8_lossy(&buf).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, body.to_string())
    }

    /// Like [`send_text`], but reads the response *while* the body is written
    /// and tolerates a write that fails because the server answered and closed
    /// first. A 413 answers in the middle of an upload, so a response read only
    /// after the write finished races the teardown that follows it.
    ///
    /// The write half is deliberately left open: shutting it down mid-upload
    /// makes hyper treat the request as truncated, which is a different failure
    /// from the one under test.
    async fn post_tolerantly(
        addr: std::net::SocketAddr,
        path: &str,
        authorization: &str,
        body: String,
    ) -> (u16, String) {
        use tokio::io::{AsyncReadExt, AsyncWriteExt};
        let stream = tokio::net::TcpStream::connect(addr).await.unwrap();
        let (mut rx, mut tx) = stream.into_split();
        let head = format!(
            "POST {path} HTTP/1.1\r\nHost: {addr}\r\nAuthorization: {authorization}\r\nConnection: close\r\nContent-Type: text/plain\r\nContent-Length: {}\r\n\r\n",
            body.len()
        );
        let reader = tokio::spawn(async move {
            let mut buf = Vec::new();
            let _ = rx.read_to_end(&mut buf).await;
            buf
        });
        let _ = tx.write_all(head.as_bytes()).await;
        let _ = tx.write_all(body.as_bytes()).await;
        let buf = reader.await.unwrap();
        let text = String::from_utf8_lossy(&buf).to_string();
        let (head, body) = text.split_once("\r\n\r\n").unwrap_or((text.as_str(), ""));
        let status = head
            .lines()
            .next()
            .and_then(|l| l.split_whitespace().nth(1))
            .and_then(|s| s.parse().ok())
            .unwrap_or(0);
        (status, body.to_string())
    }

    /// Cookie routes are auth-gated like everything else.
    #[tokio::test]
    async fn a_cookie_request_without_a_token_is_rejected() {
        let (handle, _, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-guarded".into()).await.unwrap();
        for (method, path) in [
            ("GET", format!("/profiles/{}/cookies", profile.id)),
            ("DELETE", format!("/profiles/{}/cookies", profile.id)),
            ("POST", format!("/profiles/{}/cookies/import", profile.id)),
            ("POST", format!("/profiles/{}/cookies/delete", profile.id)),
            (
                "GET",
                format!("/profiles/{}/cookies/export?format=json", profile.id),
            ),
        ] {
            let (status, _) = send(handle.local_addr(), method, &path, "", None).await;
            assert_eq!(status, 403, "{method} {path} was reachable without a token");
        }
        handle.shutdown().await;
    }

    /// An unknown profile is a 404, not a 409.
    #[tokio::test]
    async fn a_cookie_request_for_an_unknown_profile_is_not_found() {
        let (handle, token, _dir) = boot().await;
        let missing = uuid::Uuid::new_v4();
        let (status, _) = send(
            handle.local_addr(),
            "GET",
            &format!("/profiles/{missing}/cookies"),
            &format!("Bearer {token}"),
            None,
        )
        .await;
        assert_eq!(status, 404);
        handle.shutdown().await;
    }

    /// A cookie import against a stopped profile is staged, not refused: the
    /// answer says `staged` and names nothing as set. This is also the smoke
    /// that proves the route exists.
    #[tokio::test]
    async fn importing_cookies_into_a_stopped_profile_stages_them() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-idle".into()).await.unwrap();
        let netscape = "example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n";
        let (status, body) = send_text(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/cookies/import", profile.id),
            &format!("Bearer {token}"),
            netscape,
            "text/plain",
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let v: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(v["staged"], true, "{body}");
        assert_eq!(
            v["cookies"].as_array().map(|a| a.len()),
            Some(0),
            "nothing is set in a browser that is not up: {body}"
        );
        // The staged import has to actually be in the store: the response
        // would be cheap to fake, the store is not.
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 1, "import was not staged: {body}");
        handle.shutdown().await;
    }

    /// A body the parser cannot read at all is a bad request, running or not —
    /// staging would only park garbage for the next launch.
    #[tokio::test]
    async fn importing_an_unreadable_body_into_a_stopped_profile_is_a_bad_request() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-garbage".into()).await.unwrap();
        let (status, body) = send_text(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/cookies/import", profile.id),
            &format!("Bearer {token}"),
            "this is not a cookie file at all\n",
            "text/plain",
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("no cookies recognised"), "{body}");
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 0, "garbage must not be staged");
        handle.shutdown().await;
    }

    /// A body beyond the size cap is rejected before it is ever parsed or
    /// staged, so an oversized upload cannot park itself in the store.
    #[tokio::test]
    async fn importing_an_oversized_body_is_rejected() {
        let (handle, _token, dir) = boot().await;
        let svc = handle.service().clone();
        let launcher = crate::launch::Launcher::new(dir.path());
        let profile = svc.create_profile("cookie-huge".into()).await.unwrap();
        let one = "example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n";
        let huge = one.repeat(hollow_core::cookie::MAX_COOKIE_FILE_BYTES / one.len() + 1);
        let res = crate::cookies::import(&svc, &launcher, &profile.id, huge.as_bytes()).await;
        assert!(res.is_err(), "oversized body must be rejected");
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 0, "an oversized body must not be staged");
        handle.shutdown().await;
    }

    /// A drain that cannot attach must not consume the imports. Attaching
    /// before taking is load-bearing: the reverse order deletes every parked
    /// row and applies nothing, which is how a launch that lost its browser
    /// also lost the cookies the user had queued for it.
    #[tokio::test]
    async fn a_failed_attach_leaves_staged_imports_parked() {
        let (handle, token, dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-parked".into()).await.unwrap();
        for value in ["one", "two"] {
            let (status, body) = send_text(
                handle.local_addr(),
                "POST",
                &format!("/profiles/{}/cookies/import", profile.id),
                &format!("Bearer {token}"),
                &format!("example.com\tFALSE\t/\tFALSE\t0\tsid\t{value}\n"),
                "text/plain",
            )
            .await;
            assert_eq!(status, 200, "{body}");
        }
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 2, "both imports should be parked");

        // No browser was ever launched, so the drain cannot attach.
        let launcher = crate::launch::Launcher::new(dir.path());
        crate::cookies::apply_staged(&svc, &launcher, &profile.id).await;

        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(
            staged, 2,
            "a drain that could not attach must leave the imports parked"
        );
        handle.shutdown().await;
    }

    /// A file between axum's 2 MB default and the documented cookie cap is a
    /// legal import. The route buffers with the cookie limit, so the cap the
    /// docs promise is the cap a client meets — before this the body extractor
    /// refused such a file with a plain-text 413 the parser never saw.
    #[tokio::test]
    async fn a_cookie_file_past_axums_default_limit_is_accepted() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-bulky".into()).await.unwrap();
        // 3 MB of comments plus one real cookie: over the default limit,
        // inside the cap, and cheap for the parser.
        let mut file = String::with_capacity(3 * 1024 * 1024 + 64);
        while file.len() < 3 * 1024 * 1024 {
            file.push_str("# a comment line that pads the file out\n");
        }
        file.push_str("example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n");
        let (status, body) = send_text(
            handle.local_addr(),
            "POST",
            &format!("/profiles/{}/cookies/import", profile.id),
            &format!("Bearer {token}"),
            &file,
            "text/plain",
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 1, "the import was refused, not staged: {body}");
        handle.shutdown().await;
    }

    /// Past the documented cap the answer is a JSON 413, not the HTTP stack's
    /// plain-text one, so a client can show the caller why.
    #[tokio::test]
    async fn a_cookie_file_past_the_cap_is_a_json_413() {
        let (handle, token, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("cookie-oversize".into()).await.unwrap();
        let one = "example.com\tFALSE\t/\tFALSE\t0\tsid\tsecret\n";
        // Only just over the cap, so the server has read essentially the whole
        // body when it refuses: a client that still has megabytes in flight
        // gets a reset on teardown, which can swallow the response.
        let huge = one.repeat(hollow_core::cookie::MAX_COOKIE_FILE_BYTES / one.len() + 1);
        let (status, body) = post_tolerantly(
            handle.local_addr(),
            &format!("/profiles/{}/cookies/import", profile.id),
            &format!("Bearer {token}"),
            huge,
        )
        .await;
        assert_eq!(status, 413, "{body}");
        assert!(
            body.contains("\"error\""),
            "the status alone is not a message: {body}"
        );
        let staged = svc.staged_cookie_import_count(&profile.id).await.unwrap();
        assert_eq!(staged, 0, "an oversized body must not be staged");
        handle.shutdown().await;
    }
