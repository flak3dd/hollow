    use super::tests::*;

    #[tokio::test]
    async fn export_inspect_import_round_trip_over_http() {
        let (handle, token, dir) = boot().await;
        let addr = handle.local_addr();
        let auth = format!("Bearer {token}");
        let svc = handle.service().clone();

        let profile = svc.create_profile("alpha".into()).await.unwrap();
        let data = dir
            .path()
            .join("profiles")
            .join(profile.id.to_string())
            .join("data");
        std::fs::create_dir_all(data.join("Default")).unwrap();
        std::fs::write(data.join("Cookies"), b"cookie-bytes").unwrap();
        std::fs::write(data.join("Default/History"), b"history").unwrap();

        let (status, body) = send(
            addr,
            "POST",
            &format!("/profiles/{}/export", profile.id),
            &auth,
            None,
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let exported: serde_json::Value = serde_json::from_str(&body).unwrap();
        let path = exported["path"].as_str().unwrap();
        assert!(path.starts_with("archives/"), "{body}");
        assert!(exported["bytes"].as_u64().unwrap() > 0);
        assert!(dir.path().join(path).is_file());

        let (status, body) = send(
            addr,
            "POST",
            "/archives/inspect",
            &auth,
            Some(&serde_json::json!({ "path": path })),
        )
        .await;
        assert_eq!(status, 200, "{body}");
        let view: serde_json::Value = serde_json::from_str(&body).unwrap();
        assert_eq!(view["profileName"], "alpha");
        assert_eq!(view["sourceProfileId"], profile.id.to_string());
        assert_eq!(view["fileCount"], 2);

        let (status, body) = send(
            addr,
            "POST",
            "/archives/import",
            &auth,
            Some(&serde_json::json!({ "path": path })),
        )
        .await;
        assert_eq!(status, 201, "{body}");
        let imported: serde_json::Value = serde_json::from_str(&body).unwrap();
        let new_id = imported["id"].as_str().unwrap();
        assert_ne!(new_id, profile.id.to_string());
        assert_eq!(imported["name"], "alpha");

        let listed = svc.list_profiles().await.unwrap();
        assert_eq!(listed.len(), 2);

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn path_traversal_on_inspect_is_rejected() {
        let (handle, token, _dir) = boot().await;
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/archives/inspect",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "path": "archives/../../etc/passwd" })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("..") || body.contains("path"), "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn path_traversal_on_import_is_rejected() {
        let (handle, token, _dir) = boot().await;
        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/archives/import",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "path": "../secrets/master.key" })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn a_traversal_entry_in_an_archive_is_a_bad_request() {
        let (handle, token, dir) = boot().await;
        let auth = format!("Bearer {token}");
        let svc = handle.service().clone();

        let profile = svc.create_profile("evil".into()).await.unwrap();
        let manifest = hollow_profile::Manifest::new(profile, None);
        let json = serde_json::to_vec(&manifest).unwrap();
        let archives = dir.path().join("archives");
        std::fs::create_dir_all(&archives).unwrap();
        {
            use std::io::Write;
            let f = std::fs::File::create(archives.join("evil.zip")).unwrap();
            let mut zip = zip::ZipWriter::new(f);
            for (name, body) in [
                ("manifest.json".to_string(), json.as_slice()),
                ("data/../../escape".to_string(), b"pwned".as_slice()),
            ] {
                zip.start_file(name, zip::write::SimpleFileOptions::default())
                    .unwrap();
                zip.write_all(body).unwrap();
            }
            zip.finish().unwrap();
        }

        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/archives/import",
            &auth,
            Some(&serde_json::json!({ "path": "archives/evil.zip" })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("unsafe path"), "{body}");
        assert_eq!(
            svc.list_profiles().await.unwrap().len(),
            1,
            "a refused import must not insert a row"
        );

        handle.shutdown().await;
    }

    #[tokio::test]
    async fn an_empty_archive_is_a_bad_request() {
        let (handle, token, dir) = boot().await;
        std::fs::create_dir_all(dir.path().join("archives")).unwrap();
        std::fs::write(dir.path().join("archives/empty.zip"), b"").unwrap();

        let (status, body) = send(
            handle.local_addr(),
            "POST",
            "/archives/import",
            &format!("Bearer {token}"),
            Some(&serde_json::json!({ "path": "archives/empty.zip" })),
        )
        .await;
        assert_eq!(status, 400, "{body}");
        assert!(body.contains("empty"), "{body}");
        handle.shutdown().await;
    }

    #[tokio::test]
    async fn archive_routes_need_the_token() {
        let (handle, _, _dir) = boot().await;
        let svc = handle.service().clone();
        let profile = svc.create_profile("guarded".into()).await.unwrap();
        for (method, path, body) in [
            ("POST", format!("/profiles/{}/export", profile.id), None),
            (
                "POST",
                "/archives/inspect".into(),
                Some(serde_json::json!({ "path": "archives/x.zip" })),
            ),
            (
                "POST",
                "/archives/import".into(),
                Some(serde_json::json!({ "path": "archives/x.zip" })),
            ),
        ] {
            let (status, _) = send(handle.local_addr(), method, &path, "", body.as_ref()).await;
            assert_eq!(status, 403, "{method} {path} reachable without a token");
        }
        handle.shutdown().await;
    }
