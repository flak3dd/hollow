    use super::*;
    use hollow_store::MasterKey;

    fn service() -> Service {
        let secrets = Arc::new(SecretBox::new(&MasterKey::from_bytes([5u8; 32])));
        let conn = hollow_store::open_in_memory(&secrets).unwrap();
        Service::new(conn, secrets, Arc::new(Appearance::transient()))
    }

    fn input(password: Option<&str>) -> ProxyInput {
        ProxyInput {
            name: "residential".into(),
            kind: ProxyKind::Socks5,
            host: "proxy.example".into(),
            port: 1080,
            username: password.map(|_| "alice".to_string()),
            password: password.map(|p| p.to_string()),
            socks_remote_dns: Some(true),
            expected_country: Some("AU".into()),
            expected_ip: None,
            preserve_credentials: false,
        }
    }

    /// The guarantee this module exists for.
    #[tokio::test]
    async fn a_created_proxy_never_echoes_its_password() {
        let s = service();
        let view = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        assert!(view.has_credentials);

        let rendered = serde_json::to_string(&view).unwrap();
        assert!(
            !rendered.contains("hunter2"),
            "password in JSON: {rendered}"
        );
        assert!(!rendered.contains("alice"), "username in JSON: {rendered}");
    }

    #[tokio::test]
    async fn listing_proxies_never_echoes_a_password() {
        let s = service();
        s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let listed = serde_json::to_string(&s.list_proxies().await.unwrap()).unwrap();
        assert!(!listed.contains("hunter2"), "password in list: {listed}");
    }

    #[tokio::test]
    async fn fetching_one_proxy_never_echoes_a_password() {
        let s = service();
        let created = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let got = s.get_proxy(&created.id).await.unwrap();
        assert!(got.has_credentials);
        let rendered = serde_json::to_string(&got).unwrap();
        assert!(!rendered.contains("hunter2"));
    }

    #[tokio::test]
    async fn credentials_are_stored_and_still_work() {
        // Redaction on the way out must not mean the password was thrown away:
        // a proxy the API cannot actually use would be worse than a leak.
        let s = service();
        let created = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let conn = s.conn.lock().await;
        let stored = ProxyStore::new(&conn, &s.secrets)
            .get_with_credentials(&created.id)
            .unwrap();
        assert_eq!(stored.config.credentials.unwrap().password, "hunter2");
    }

    #[tokio::test]
    async fn a_username_without_a_password_is_rejected() {
        let s = service();
        let mut i = input(None);
        i.username = Some("alice".into());
        assert!(matches!(
            s.create_proxy(i).await.unwrap_err(),
            ApiError::BadRequest(_)
        ));
    }

    #[tokio::test]
    async fn an_invalid_proxy_is_a_client_error() {
        let s = service();
        let mut i = input(None);
        i.host = String::new();
        let err = s.create_proxy(i).await.unwrap_err();
        assert_eq!(err.status(), 400);
    }

    #[tokio::test]
    async fn updating_replaces_rather_than_merges() {
        let s = service();
        let created = s.create_proxy(input(Some("hunter2"))).await.unwrap();

        // Same id, different name and no credentials.
        let mut second = input(None);
        second.name = "renamed".into();
        let updated = s.update_proxy(&created.id, second).await.unwrap();

        assert_eq!(updated.name, "renamed");
        assert!(!updated.has_credentials, "the old credential survived");

        let conn = s.conn.lock().await;
        let stored = ProxyStore::new(&conn, &s.secrets)
            .get_with_credentials(&created.id)
            .unwrap();
        assert!(stored.config.credentials.is_none());
    }

    /// Reseals one row's credentials under a key this service does not hold.
    ///
    /// That is the state a real install is left in when the master key is
    /// generated again beside an existing database: every sealed row stays
    /// exactly as it was and no longer opens. Reproduced at the row on purpose,
    /// rather than by building a second `Service` around another key: that would
    /// test a different thing (one store reading another store's file) and not
    /// the behaviour a caller sees.
    async fn reseal_under_another_key(s: &Service, id: &ProxyId) {
        let other = SecretBox::new(&MasterKey::from_bytes([9u8; 32]));
        let body = r#"{"username":"alice","password":"hunter2"}"#;
        let resealed = other.seal(&id.to_string(), body).unwrap();
        let conn = s.conn.lock().await;
        conn.execute(
            "UPDATE proxies SET credentials = ?1 WHERE id = ?2",
            rusqlite::params![resealed, id.to_string()],
        )
        .unwrap();
    }

    /// The fault the user actually hit: a launch stopped by a password that
    /// cannot be unsealed. It has to name the proxy and the remedy, because
    /// nothing about "internal error" suggests either.
    #[tokio::test]
    async fn a_launch_through_an_unopenable_password_names_the_proxy_and_the_remedy() {
        let s = service();
        let proxy = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let mut profile = s.create_profile("behind it".into()).await.unwrap();
        profile.proxy_id = Some(proxy.id);
        {
            let conn = s.conn.lock().await;
            hollow_store::upsert_profile(&conn, &profile).unwrap();
        }
        reseal_under_another_key(&s, &proxy.id).await;

        let err = s.profile_proxy(&profile.id).await.unwrap_err();
        assert_eq!(
            err.status(),
            409,
            "a password the user can re-enter is a conflict, not a server fault: {err:?}"
        );
        let message = err.to_string();
        assert!(
            message.contains("residential"),
            "proxy not named: {message}"
        );
        assert!(message.contains("re-enter"), "no remedy offered: {message}");
        assert!(
            !message.contains("hunter2"),
            "the withheld secret must not be echoed back: {message}"
        );
    }

    /// The wire body for the same fault: additive `code`/`subject_id`/
    /// `subject_name` keys so a client can offer "Fix <proxy>" as a button,
    /// with the `error` sentence and its own message byte-identical to before.
    #[tokio::test]
    async fn an_unopenable_password_409_carries_structured_remediation() {
        let s = service();
        let proxy = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        let mut profile = s.create_profile("behind it".into()).await.unwrap();
        profile.proxy_id = Some(proxy.id);
        {
            let conn = s.conn.lock().await;
            hollow_store::upsert_profile(&conn, &profile).unwrap();
        }
        reseal_under_another_key(&s, &proxy.id).await;

        let err = s.profile_proxy(&profile.id).await.unwrap_err();
        let detail = err
            .detail()
            .expect("409 with a re-enterable password must carry detail");
        assert_eq!(detail.code, PROXY_CREDENTIAL_UNLOCK);
        assert_eq!(detail.subject_id, proxy.id.to_string());
        assert_eq!(detail.subject_name, "residential");
        // The sentence the body's `error` key carries must not grow a prefix or
        // a code: a human reads exactly what they read before this existed.
        assert_eq!(err.sentence(), err.to_string());

        // Sentence captured before `into_response` consumes the error.
        let sentence = err.sentence();
        let response = axum::response::IntoResponse::into_response(err);
        let bytes = axum::body::to_bytes(response.into_body(), 64 * 1024)
            .await
            .unwrap();
        let json: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(json["error"], json!(sentence));
        assert_eq!(json["code"], json!(PROXY_CREDENTIAL_UNLOCK));
        assert_eq!(json["subject_id"], json!(proxy.id.to_string()));
        assert_eq!(json["subject_name"], json!("residential"));
    }

    /// The same fault seen through the proxy editor rather than a launch, which
    /// is where the user goes to fix it.
    #[tokio::test]
    async fn reading_an_unopenable_proxy_names_the_proxy_and_the_remedy() {
        let s = service();
        let proxy = s.create_proxy(input(Some("hunter2"))).await.unwrap();
        reseal_under_another_key(&s, &proxy.id).await;

        let err = s.get_proxy(&proxy.id).await.unwrap_err();
        assert_eq!(err.status(), 409);
        let message = err.to_string();
        assert!(
            message.contains("residential"),
            "proxy not named: {message}"
        );
        assert!(message.contains("re-enter"), "no remedy: {message}");
        // The editor path carries the same structured remediation, so a client
        // fixing the proxy where the error surfaced is not a worse experience
        // than fixing it from a launch banner.
        let detail = err.detail().expect("editor path must carry detail too");
        assert_eq!(detail.code, PROXY_CREDENTIAL_UNLOCK);
        assert_eq!(detail.subject_id, proxy.id.to_string());
    }

    /// A conflict with no client-side fix (delete-in-use) must not grow the
    /// additive keys: only the one failure a user can clear themselves does.
    #[tokio::test]
    async fn a_plain_conflict_carries_no_detail() {
        let s = service();
        let proxy = s.create_proxy(input(None)).await.unwrap();
        let mut profile = s.create_profile("uses it".into()).await.unwrap();
        profile.proxy_id = Some(proxy.id);
        {
            let conn = s.conn.lock().await;
            hollow_store::upsert_profile(&conn, &profile).unwrap();
        }
        let err = s.delete_proxy(&proxy.id).await.unwrap_err();
        assert_eq!(err.status(), 409);
        assert!(err.detail().is_none(), "no user-clearable remedy here");
    }

    /// A profile with no proxy has no credential to unseal, so nothing about
    /// this may reach an unproxied launch.
    #[tokio::test]
    async fn a_profile_without_a_proxy_needs_no_credentials() {
        let s = service();
        let profile = s.create_profile("direct".into()).await.unwrap();
        assert!(s.profile_proxy(&profile.id).await.unwrap().is_none());
    }

    #[tokio::test]
    async fn updating_a_missing_proxy_is_a_404() {
        let s = service();
        let err = s
            .update_proxy(&ProxyId::new(), input(None))
            .await
            .unwrap_err();
        assert_eq!(err.status(), 404);
    }

    #[tokio::test]
    async fn deleting_a_proxy_in_use_is_a_conflict() {
        let s = service();
        let proxy = s.create_proxy(input(None)).await.unwrap();
        let mut profile = s.create_profile("uses it".into()).await.unwrap();
        profile.proxy_id = Some(proxy.id);
        let conn = s.conn.lock().await;
        hollow_store::upsert_profile(&conn, &profile).unwrap();
        drop(conn);

        assert_eq!(s.delete_proxy(&proxy.id).await.unwrap_err().status(), 409);
        // And it is still there.
        assert!(s.get_proxy(&proxy.id).await.is_ok());
    }

    #[tokio::test]
    async fn profiles_round_trip() {
        let s = service();
        let p = s.create_profile("alpha".into()).await.unwrap();
        assert_eq!(s.get_profile(&p.id).await.unwrap().name, "alpha");
        assert_eq!(s.list_profiles().await.unwrap().len(), 1);
        s.delete_profile(&p.id).await.unwrap();
        assert_eq!(s.get_profile(&p.id).await.unwrap_err().status(), 404);
    }

    /// The plain create must still work, because the existing panel sends only
    /// a name. This is the regression test for adding a richer body.
    #[tokio::test]
    async fn creating_with_only_a_name_still_works() {
        let s = service();
        let p = s.create_profile("alpha".into()).await.unwrap();
        assert_eq!(p.settings, hollow_core::BrowserSettings::default());
        // The colour is picked from the palette by profile id, so it is not
        // the default entry. Asserting it is a parseable colour rather than
        // pinning one value that is derived, not chosen.
        assert_eq!(WindowColor::parse(p.color.as_str()), p.color);
    }

    #[tokio::test]
    async fn settings_can_be_set_at_creation() {
        let s = service();
        let spec = ProfileSpec {
            name: "quiet".into(),
            settings: Some(hollow_core::BrowserSettings {
                headless: true,
                timezone: Some("Europe/London".into()),
                ..Default::default()
            }),
            ..Default::default()
        };
        let p = s.create_profile_spec(spec).await.unwrap();
        assert!(p.settings.headless);
        assert_eq!(p.settings.timezone.as_deref(), Some("Europe/London"));
    }

    #[tokio::test]
    async fn homepage_persists_on_create_and_update() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "home".into(),
                settings: Some(hollow_core::BrowserSettings {
                    homepage: Some("https://example.com/start".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(
            p.settings.homepage.as_deref(),
            Some("https://example.com/start")
        );

        let updated = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    settings: Some(hollow_core::BrowserSettings {
                        homepage: Some("https://hollow.test/".into()),
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            updated.settings.homepage.as_deref(),
            Some("https://hollow.test/")
        );

        let reset = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    settings: Some(hollow_core::BrowserSettings::default()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            reset.settings.homepage.as_deref(),
            Some(hollow_core::browser::DEFAULT_HOMEPAGE),
            "resetting settings restores the shipped default homepage"
        );

        let cleared = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    settings: Some(hollow_core::BrowserSettings {
                        homepage: None,
                        ..Default::default()
                    }),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            cleared.settings.homepage.is_none(),
            "explicit null homepage clears the default"
        );
    }

    #[tokio::test]
    async fn an_invalid_homepage_is_refused_at_creation() {
        let s = service();
        let err = s
            .create_profile_spec(ProfileSpec {
                name: "bad home".into(),
                settings: Some(hollow_core::BrowserSettings {
                    homepage: Some("javascript:alert(1)".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap_err();
        assert_eq!(err.status(), 400);
    }

    /// Opting in writes timezone / Accept-Language from the proxy's expected
    /// country on save, so the form shows what launch will apply.
    #[tokio::test]
    async fn auto_adjust_fills_locale_from_proxy_country_on_save() {
        let s = service();
        let proxy = s.create_proxy(input(None)).await.unwrap();
        assert_eq!(proxy.expected_country.as_deref(), Some("AU"));

        let p = s
            .create_profile_spec(ProfileSpec {
                name: "geo sync".into(),
                proxy_id: Some(Some(proxy.id)),
                settings: Some(hollow_core::BrowserSettings {
                    auto_adjust_from_proxy_geo: true,
                    timezone: Some("UTC".into()),
                    accept_languages: Some("en".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        assert_eq!(p.settings.timezone.as_deref(), Some("Australia/Sydney"));
        assert!(
            p.settings
                .accept_languages
                .as_deref()
                .unwrap()
                .contains("en-AU"),
            "{:?}",
            p.settings.accept_languages
        );
        assert!(p.settings.auto_adjust_from_proxy_geo);
    }

    /// No expected_country (and unlisted codes) must leave free-form values alone.
    #[tokio::test]
    async fn auto_adjust_leaves_settings_when_proxy_geo_unknown() {
        let s = service();
        let mut bare = input(None);
        bare.expected_country = None;
        let proxy = s.create_proxy(bare).await.unwrap();

        let p = s
            .create_profile_spec(ProfileSpec {
                name: "unknown geo".into(),
                proxy_id: Some(Some(proxy.id)),
                settings: Some(hollow_core::BrowserSettings {
                    auto_adjust_from_proxy_geo: true,
                    timezone: Some("Europe/London".into()),
                    accept_languages: Some("en-GB".into()),
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        assert_eq!(p.settings.timezone.as_deref(), Some("Europe/London"));
        assert_eq!(p.settings.accept_languages.as_deref(), Some("en-GB"));
    }

    /// Validation belongs at the door. A profile that stores a reserved flag
    /// would fail at launch, minutes later, with a much worse error.
    #[tokio::test]
    async fn a_reserved_argument_is_refused_at_creation() {
        let s = service();
        let spec = ProfileSpec {
            name: "escapee".into(),
            settings: Some(hollow_core::BrowserSettings {
                extra_args: vec!["--user-data-dir=/tmp/shared".into()],
                ..Default::default()
            }),
            ..Default::default()
        };
        let err = s.create_profile_spec(spec).await.unwrap_err();
        assert_eq!(err.status(), 400);
        assert!(
            !s.list_profiles()
                .await
                .unwrap()
                .iter()
                .any(|p| p.name == "escapee"),
            "a rejected profile was stored anyway"
        );
    }

    #[tokio::test]
    async fn an_overlong_user_agent_is_refused_at_creation() {
        let s = service();
        let spec = ProfileSpec {
            name: "padded".into(),
            settings: Some(hollow_core::BrowserSettings {
                user_agent: Some("x".repeat(4096)),
                ..Default::default()
            }),
            ..Default::default()
        };
        assert_eq!(s.create_profile_spec(spec).await.unwrap_err().status(), 400);
    }

    #[tokio::test]
    async fn updating_changes_what_was_sent() {
        let s = service();
        let p = s.create_profile("before".into()).await.unwrap();
        let spec = ProfileSpec {
            name: "after".into(),
            settings: Some(hollow_core::BrowserSettings {
                headless: true,
                ..Default::default()
            }),
            ..Default::default()
        };
        let updated = s.update_profile(&p.id, spec).await.unwrap();
        assert_eq!(updated.name, "after");
        assert!(updated.settings.headless);
        assert_eq!(updated.id, p.id, "an update changed the profile's id");
    }

    /// `settings` is atomic, so an *empty* object is how a client asks for the
    /// defaults back. Omitting the key is how it asks to leave them alone.
    #[tokio::test]
    async fn settings_replace_wholesale_but_omitting_the_key_changes_nothing() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "was headful".into(),
                settings: Some(hollow_core::BrowserSettings {
                    headless: true,
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();

        let untouched = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            untouched.settings.headless,
            "leaving the key out should not clear a setting"
        );

        let reset = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    settings: Some(Default::default()),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert!(
            !reset.settings.headless,
            "an empty object should reset settings"
        );
    }

    /// Merge, not replace, for the independently meaningful fields.
    #[tokio::test]
    async fn changing_one_field_leaves_the_others_alone() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "original".into(),
                color: Some("#112233".into()),
                ..Default::default()
            })
            .await
            .unwrap();

        let renamed = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: "renamed".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(renamed.name, "renamed");
        assert_eq!(
            renamed.color.as_str(),
            "#112233",
            "a rename cleared the colour"
        );
    }

    #[tokio::test]
    async fn updating_something_that_does_not_exist_is_a_404() {
        let s = service();
        let spec = ProfileSpec {
            name: "ghost".into(),
            ..Default::default()
        };
        assert_eq!(
            s.update_profile(&ProfileId::new(), spec)
                .await
                .unwrap_err()
                .status(),
            404
        );
    }

    /// A proxy id that does not exist would launch the browser with no proxy at
    /// all, thinking it was proxied. That is a silent leak of the real IP, so
    /// it is refused at the door instead.
    #[tokio::test]
    async fn attaching_an_unknown_proxy_is_refused() {
        let s = service();
        let spec = ProfileSpec {
            name: "dangling".into(),
            proxy_id: Some(Some(ProxyId::new())),
            ..Default::default()
        };
        assert_eq!(s.create_profile_spec(spec).await.unwrap_err().status(), 404);
        assert!(s.list_profiles().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn attaching_a_real_proxy_is_accepted() {
        let s = service();
        let proxy = s.create_proxy(input(Some("secret"))).await.unwrap();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "proxied".into(),
                proxy_id: Some(Some(proxy.id)),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(p.proxy_id, Some(proxy.id));
    }
    fn melbourne_identity() -> IdentityInput {
        IdentityInput {
            timezone: "Australia/Melbourne".into(),
            timezone_offset_minutes: 600,
            language: "en-AU".into(),
            languages: vec!["en-AU".into(), "en".into()],
            latitude: -37.8136,
            longitude: 144.9631,
            accuracy_metres: 50,
            claimed_os: ClaimedOs::Macos,
        }
    }

    #[tokio::test]
    async fn create_identity_attach_profile_get_returns_ids() {
        let s = service();
        let identity = s.create_identity(melbourne_identity()).await.unwrap();

        let p = s
            .create_profile_spec(ProfileSpec {
                name: "attached".into(),
                identity_id: Some(Some(identity.id)),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(p.identity_id, Some(identity.id));

        let got = s.get_profile(&p.id).await.unwrap();
        assert_eq!(got.identity_id, Some(identity.id));
    }

    #[tokio::test]
    async fn attaching_an_unknown_identity_is_refused() {
        let s = service();
        let spec = ProfileSpec {
            name: "dangling-identity".into(),
            identity_id: Some(Some(IdentityId::new())),
            ..Default::default()
        };
        assert_eq!(s.create_profile_spec(spec).await.unwrap_err().status(), 404);
        assert!(s.list_profiles().await.unwrap().is_empty());
    }

    #[tokio::test]
    async fn deleting_an_identity_in_use_is_a_conflict() {
        let s = service();
        let identity = s.create_identity(melbourne_identity()).await.unwrap();
        s.create_profile_spec(ProfileSpec {
            name: "uses-it".into(),
            identity_id: Some(Some(identity.id)),
            ..Default::default()
        })
        .await
        .unwrap();
        assert_eq!(
            s.delete_identity(&identity.id).await.unwrap_err().status(),
            409
        );
        assert!(s.get_identity(&identity.id).await.is_ok());
    }

    #[tokio::test]
    async fn identities_round_trip() {
        let s = service();
        let identity = s.create_identity(melbourne_identity()).await.unwrap();
        let got = s.get_identity(&identity.id).await.unwrap();
        assert_eq!(got.timezone, "Australia/Melbourne");
        assert_eq!(s.list_identities().await.unwrap().len(), 1);

        let updated = s
            .update_identity(
                &identity.id,
                IdentityInput {
                    timezone: "Europe/Berlin".into(),
                    language: "de-DE".into(),
                    languages: vec!["de-DE".into()],
                    latitude: 52.52,
                    longitude: 13.405,
                    ..melbourne_identity()
                },
            )
            .await
            .unwrap();
        assert_eq!(updated.timezone, "Europe/Berlin");

        s.delete_identity(&identity.id).await.unwrap();
        assert_eq!(
            s.get_identity(&identity.id).await.unwrap_err().status(),
            404
        );
    }

    #[tokio::test]
    async fn clearing_proxy_id_with_null_detaches() {
        let s = service();
        let proxy = s.create_proxy(input(Some("secret"))).await.unwrap();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "proxied".into(),
                proxy_id: Some(Some(proxy.id)),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(p.proxy_id, Some(proxy.id));

        let cleared = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    proxy_id: Some(None),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(cleared.proxy_id, None, "JSON null must detach the proxy");

        // Re-attach, then omit the key — merge must leave the proxy alone.
        let reattached = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    proxy_id: Some(Some(proxy.id)),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(reattached.proxy_id, Some(proxy.id));
        let renamed = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: "still-proxied".into(),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(
            renamed.proxy_id,
            Some(proxy.id),
            "absent proxy_id must not clear an attached proxy"
        );
    }

    #[tokio::test]
    async fn clearing_identity_with_null_detaches() {
        let s = service();
        let identity = s.create_identity(melbourne_identity()).await.unwrap();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "attached".into(),
                identity_id: Some(Some(identity.id)),
                ..Default::default()
            })
            .await
            .unwrap();

        let cleared = s
            .update_profile(
                &p.id,
                ProfileSpec {
                    name: p.name.clone(),
                    identity_id: Some(None),
                    ..Default::default()
                },
            )
            .await
            .unwrap();
        assert_eq!(cleared.identity_id, None);
    }

    #[tokio::test]
    async fn the_id_survives_a_round_trip_through_the_store() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "kept".into(),
                color: Some("#112233".into()),
                settings: Some(hollow_core::BrowserSettings {
                    extra_args: vec!["--mute-audio".into()],
                    ..Default::default()
                }),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(s.get_profile(&p.id).await.unwrap(), p);
    }

    /// A colour that cannot be parsed degrades to the palette default rather
    /// than failing the request, matching how a corrupt stored row is read.
    #[tokio::test]
    async fn a_bad_colour_does_not_fail_the_request() {
        let s = service();
        let p = s
            .create_profile_spec(ProfileSpec {
                name: "odd colour".into(),
                color: Some("chartreuse".into()),
                ..Default::default()
            })
            .await
            .unwrap();
        assert_eq!(p.color, WindowColor::default());
    }
