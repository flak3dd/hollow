    use super::tests::*;
    use super::*;

    /// A SOCKS5 upstream that answers a handshake and nothing else.
    ///
    /// Enough for `ProxyManager::start`, which probes the upstream before
    /// binding, and enough to prove the local endpoint is listening afterwards.
    fn live_upstream() -> u16 {
        use hollow_proxy::socks5;
        use std::net::{Ipv4Addr, SocketAddr, TcpListener};
        use std::thread;

        let l = TcpListener::bind(SocketAddr::from((Ipv4Addr::LOCALHOST, 0))).unwrap();
        let port = l.local_addr().unwrap().port();
        thread::spawn(move || {
            for c in l.incoming() {
                let Ok(mut c) = c else { continue };
                thread::spawn(move || {
                    let _ = socks5::read_greeting(&mut c);
                    let _ = socks5::write_method(&mut c, socks5::METHOD_NONE);
                    if socks5::read_connect(&mut c).is_ok() {
                        let _ = socks5::write_reply(
                            &mut c,
                            socks5::REP_SUCCEEDED,
                            "127.0.0.1:0".parse().unwrap(),
                        );
                    }
                    let _ = c.shutdown(std::net::Shutdown::Both);
                });
            }
        });
        port
    }

    /// The local address the browser was told to proxy through.
    ///
    /// The value is a `socks5://` URI rather than a bare `host:port`, so the
    /// scheme has to come off before it can be dialled.
    fn local_proxy_addr(args: &[String]) -> std::net::SocketAddr {
        let arg = args
            .iter()
            .find(|a| a.starts_with("--proxy-server="))
            .expect("no --proxy-server on a profiled launch");
        arg.trim_start_matches("--proxy-server=")
            .trim_start_matches("socks5://")
            .parse()
            .expect("malformed --proxy-server")
    }

    fn upstream_config(port: u16) -> hollow_core::ProxyConfig {
        hollow_core::ProxyConfig::new("stub", hollow_core::ProxyKind::Socks5, "127.0.0.1", port)
    }

    /// The bug this whole module exists for.
    ///
    /// `ProxyHandle` stops its endpoint when dropped. A launch that held the
    /// handle only for its own duration would point the browser at a port that
    /// stopped listening the moment `launch` returned - a browser that starts
    /// successfully and then cannot reach anything, which reads as "the proxy
    /// is broken" rather than "Hollow threw its own endpoint away".
    #[tokio::test]
    async fn a_proxied_launch_leaves_its_endpoint_listening() {
        let r = root("proxy-alive");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let upstream = upstream_config(live_upstream());
        let l = Launcher::new(&r);
        let profile = Profile::new("proxied".into()).unwrap();
        l.launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap();

        // The browser was told to use a port. That port must still answer.
        // The registry is the oracle here, not a socket. A dropped handle stops
        // the endpoint through a background task, so dialling immediately
        // afterwards races the close and can pass even when the endpoint has
        // already been unregistered. Registration has no such window.
        assert!(
            l.proxies.upstream_for(profile.id).is_some(),
            "the proxy endpoint was unregistered the moment launch returned"
        );

        let addr = local_proxy_addr(&args_of(&log));
        let reachable =
            std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_secs(2));
        assert!(
            reachable.is_ok(),
            "the browser was pointed at {addr} but nothing is listening there"
        );

        l.stop(&profile.id).await.unwrap();
    }

    /// The other half of the contract: the endpoint must not outlive the browser.
    /// A listener left behind keeps a connection to the upstream open and offers
    /// a local port anyone on the machine could use.
    #[tokio::test]
    async fn stopping_a_browser_stops_its_proxy() {
        let r = root("proxy-stop");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let upstream = upstream_config(live_upstream());
        let l = Launcher::new(&r);
        let profile = Profile::new("proxied".into()).unwrap();
        l.launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap();

        let addr = local_proxy_addr(&args_of(&log));

        l.stop(&profile.id).await.unwrap();
        // The listener is closed asynchronously, so give it a moment before
        // concluding it is gone.
        let mut still_up = true;
        for _ in 0..40 {
            still_up =
                std::net::TcpStream::connect_timeout(&addr, std::time::Duration::from_millis(100))
                    .is_ok();
            if !still_up {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            !still_up,
            "the proxy endpoint outlived the browser at {addr}"
        );
    }

    /// A user who closes the window must be able to start the profile again.
    /// Without reaping, the exited process keeps its entry and every later launch
    /// is refused as `already_running` until Hollow itself restarts.
    #[tokio::test]
    async fn a_browser_that_exits_on_its_own_can_be_launched_again() {
        let r = root("relaunch");
        let log = r.join("args.log");
        let binary = stub_engine_exits(&r.join("src"), &log);
        pin(&r, &binary);

        let l = Launcher::new(&r);
        let profile = Profile::new("reopen".into()).unwrap();
        l.launch(&profile, None, None, false).await.unwrap();

        // Generous, because the stub is a forked shell that has to be scheduled,
        // start, and exit, and a loaded machine can take a while over that. Two
        // seconds was enough on an idle one and flaky under a full test run,
        // which is exactly the condition where this test is least useful.
        let mut exited = false;
        for _ in 0..600 {
            if l.is_running(&profile.id).await == Some(false) {
                exited = true;
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(25));
        }
        assert!(
            exited,
            "the stub never reported itself exited (log written: {})",
            log.exists()
        );

        // The point of the test: this must not be refused as already running.
        l.launch(&profile, None, None, false)
            .await
            .expect("a profile whose browser exited should start again");
    }

    /// A launch that fails after the proxy is up must take the proxy down again.
    ///
    /// The failure is forced by putting a regular file where the profile's data
    /// directory needs to be, which is a step that happens after the proxy has
    /// been started and before the browser exists.
    #[tokio::test]
    async fn a_failed_launch_leaves_no_proxy_behind() {
        let r = root("proxy-fail");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let profile = Profile::new("doomed".into()).unwrap();
        // A file where a directory has to go.
        std::fs::create_dir_all(r.join("profiles")).unwrap();
        std::fs::write(
            r.join("profiles").join(profile.id.to_string()),
            "in the way",
        )
        .unwrap();

        let upstream = upstream_config(live_upstream());
        let l = Launcher::new(&r);
        let err = l
            .launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap_err();
        assert!(matches!(err, LaunchError::Spawn(_)), "got {err:?}");

        // Nothing should be listening on the profile's proxy: the handle is gone,
        // so the manager has nothing bound.
        assert!(
            l.proxies.upstream_for(profile.id).is_none(),
            "a failed launch left its proxy running"
        );
    }

    /// The same failure must not cost a debug port.
    ///
    /// The count of reservations is the oracle, not the number that comes back.
    /// `allocate_port` skips any port it believes is taken, so on a machine with
    /// something else listening the returned number is whatever was free that
    /// moment, and asserting on it would be a test of the developer's desktop.
    /// The reservation count is entirely internal, so this holds anywhere.
    #[tokio::test]
    async fn a_failed_launch_returns_its_debug_port() {
        let r = root("port-return");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let l = Launcher::new(&r);
        let reserved = l.supervisor.lock().await.reserved_port_count();
        assert_eq!(reserved, 0, "nothing has been launched yet");

        std::fs::create_dir_all(r.join("profiles")).unwrap();
        for i in 0..5 {
            let profile = Profile::new(format!("doomed-{i}")).unwrap();
            // A file where the profile's data directory has to go: a failure
            // after the port is reserved but before the browser exists.
            std::fs::write(
                r.join("profiles").join(profile.id.to_string()),
                "in the way",
            )
            .unwrap();
            assert!(
                l.launch(&profile, None, None, false).await.is_err(),
                "the blocked data directory should have failed the launch"
            );
        }

        assert_eq!(
            l.supervisor.lock().await.reserved_port_count(),
            0,
            "a failed launch kept its debug port reserved"
        );

        // And a working launch reserves exactly one, which a stop gives back.
        let profile = Profile::new("ok".into()).unwrap();
        l.launch(&profile, None, None, false)
            .await
            .expect("a launch after several failures should still work");
        assert_eq!(
            l.supervisor.lock().await.reserved_port_count(),
            1,
            "a running browser holds exactly one port"
        );
        l.stop(&profile.id).await.unwrap();
        assert_eq!(
            l.supervisor.lock().await.reserved_port_count(),
            0,
            "stopping gave the port back"
        );
    }

    /// Verification is a round trip to a third party, so it should only happen
    /// when the profile said what it expected. Getting this backwards is
    /// expensive in one direction and dangerous in the other.
    #[test]
    fn egress_is_verified_only_when_the_profile_expects_something() {
        let mut cfg = upstream_config(1080);
        assert!(
            !verifies_egress(&cfg),
            "no expectation means nothing to check"
        );

        cfg.expected_country = Some("US".into());
        assert!(verifies_egress(&cfg), "a stated country must be checked");

        let mut ip_only = upstream_config(1080);
        ip_only.expected_ip = Some("203.0.113.7".into());
        assert!(verifies_egress(&ip_only), "a stated IP must be checked");
    }

    /// A profile that expects a specific exit must not be launched through an
    /// unverified proxy. The manager refuses this combination, and the refusal
    /// has to reach the caller rather than being papered over.
    #[tokio::test]
    async fn a_failed_proxy_start_is_reported_rather_than_ignored() {
        let r = root("proxy-refused");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        // Nothing is listening on this port, so the reachability probe fails.
        let upstream = upstream_config(1);
        let l = Launcher::new(&r);
        let profile = Profile::new("noproxy".into()).unwrap();
        let err = l
            .launch(&profile, Some(&upstream), None, false)
            .await
            .unwrap_err();
        assert!(matches!(err, LaunchError::Proxy(_)), "got {err:?}");
        assert_eq!(l.is_running(&profile.id).await, None);
    }

    #[test]
    fn attached_identity_wins_over_free_form_settings() {
        let settings = BrowserSettings {
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            user_agent: Some("HollowTest/1.0".into()),
            ..Default::default()
        };
        let identity = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8136, 144.9631);
        let o = post_launch_overrides_for(&settings, Some(&identity), None);
        assert_eq!(o.timezone.as_deref(), Some("Australia/Melbourne"));
        assert_eq!(o.accept_languages.as_deref(), Some("en-AU"));
        assert_eq!(o.user_agent.as_deref(), Some("HollowTest/1.0"));
        let geo = o.geolocation.expect("identity supplies geolocation");
        assert!((geo.latitude - (-37.8136)).abs() < 1e-9);
        assert!((geo.longitude - 144.9631).abs() < 1e-9);
    }

    #[test]
    fn without_identity_free_form_settings_apply() {
        let settings = BrowserSettings {
            timezone: Some("Europe/London".into()),
            accept_languages: Some("en-GB".into()),
            ..Default::default()
        };
        let o = post_launch_overrides_for(&settings, None, None);
        assert_eq!(o.timezone.as_deref(), Some("Europe/London"));
        assert_eq!(o.accept_languages.as_deref(), Some("en-GB"));
        assert!(o.geolocation.is_none());
    }

    #[test]
    fn proxy_geo_fills_locale_when_toggle_on_and_no_identity() {
        let settings = BrowserSettings {
            auto_adjust_from_proxy_geo: true,
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            ..Default::default()
        };
        let o = post_launch_overrides_for(&settings, None, Some("DE"));
        assert_eq!(o.timezone.as_deref(), Some("Europe/Berlin"));
        assert!(
            o.accept_languages.as_deref().unwrap().starts_with("de-DE"),
            "{:?}",
            o.accept_languages
        );
    }

    #[test]
    fn identity_still_wins_over_proxy_geo_auto_adjust() {
        let settings = BrowserSettings {
            auto_adjust_from_proxy_geo: true,
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            user_agent: Some("HollowTest/1.0".into()),
            ..Default::default()
        };
        let identity = GeoIdentity::new("Australia/Melbourne", "en-AU", -37.8136, 144.9631);
        let o = post_launch_overrides_for(&settings, Some(&identity), Some("DE"));
        assert_eq!(o.timezone.as_deref(), Some("Australia/Melbourne"));
        assert_eq!(o.accept_languages.as_deref(), Some("en-AU"));
        assert_eq!(o.user_agent.as_deref(), Some("HollowTest/1.0"));
    }

    /// Unknown / missing country must not wipe the user's free-form values.
    #[test]
    fn unknown_proxy_geo_leaves_free_form_settings() {
        let settings = BrowserSettings {
            auto_adjust_from_proxy_geo: true,
            timezone: Some("Europe/London".into()),
            accept_languages: Some("en-GB".into()),
            ..Default::default()
        };
        let o = post_launch_overrides_for(&settings, None, None);
        assert_eq!(o.timezone.as_deref(), Some("Europe/London"));
        assert_eq!(o.accept_languages.as_deref(), Some("en-GB"));

        let o2 = post_launch_overrides_for(&settings, None, Some("ZZ"));
        assert_eq!(o2.timezone.as_deref(), Some("Europe/London"));
        assert_eq!(o2.accept_languages.as_deref(), Some("en-GB"));
    }

    #[test]
    fn toggle_off_ignores_proxy_country() {
        let settings = BrowserSettings {
            auto_adjust_from_proxy_geo: false,
            timezone: Some("UTC".into()),
            accept_languages: Some("en".into()),
            ..Default::default()
        };
        let o = post_launch_overrides_for(&settings, None, Some("DE"));
        assert_eq!(o.timezone.as_deref(), Some("UTC"));
        assert_eq!(o.accept_languages.as_deref(), Some("en"));
    }

    #[test]
    fn singleton_lock_pid_requires_matching_host_and_user_data_dir() {
        let dir = PathBuf::from("/tmp/hollow-test-profile/data");
        let args = |_pid: u32| {
            Some(
                "/Applications/Google Chrome.app --user-data-dir=/tmp/hollow-test-profile/data"
                    .into(),
            )
        };
        assert_eq!(
            singleton_lock_owned_pid("myhost.local-4242", 9999, Some("myhost.local"), &args, &dir),
            Some(4242)
        );
        // Short hostname match works too.
        assert_eq!(
            singleton_lock_owned_pid("myhost-4242", 9999, Some("myhost.local"), &args, &dir),
            Some(4242)
        );
        // Rejects pid <= 1 and current pid.
        assert_eq!(
            singleton_lock_owned_pid("myhost-0", 9999, Some("myhost"), &args, &dir),
            None
        );
        assert_eq!(
            singleton_lock_owned_pid("myhost-1", 9999, Some("myhost"), &args, &dir),
            None
        );
        assert_eq!(
            singleton_lock_owned_pid("myhost-9999", 9999, Some("myhost"), &args, &dir),
            None
        );
        // Rejects foreign host or unrelated command line.
        assert_eq!(
            singleton_lock_owned_pid("otherbox-4242", 9999, Some("myhost"), &args, &dir),
            None
        );
        let unrelated = |_pid: u32| Some("/usr/libexec/some-daemon --foo".into());
        assert_eq!(
            singleton_lock_owned_pid("myhost-4242", 9999, Some("myhost"), &unrelated, &dir),
            None
        );
    }

    #[tokio::test]
    async fn proxy_required_blocks_direct_launch_until_proxy_attached_or_cleared() {
        let r = root("proxy-required");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let l = Launcher::new(&r);
        let mut profile = Profile::new("needs-proxy".into()).unwrap();
        profile.proxy_required = true;

        let err = l.launch(&profile, None, None, false).await.unwrap_err();
        assert!(matches!(err, LaunchError::ProxyRequired), "got {err:?}");
        assert_eq!(Launcher::error_json(&err)["error"], "proxy_required");
        assert_eq!(l.is_running(&profile.id).await, None);

        profile.proxy_required = false;
        let launched = l.launch(&profile, None, None, false).await.unwrap();
        assert!(launched.debug_port >= 9222);
        l.stop(&profile.id).await.unwrap();
    }

    #[tokio::test]
    async fn concurrent_and_cross_launcher_launches_admit_only_one_owner() {
        let r = root("lease-concurrency");
        let log = r.join("args.log");
        let binary = stub_engine(&r.join("src"), &log);
        pin(&r, &binary);

        let l1 = Launcher::new(&r);
        let l2 = Launcher::new(&r);
        let profile = Profile::new("single-owner".into()).unwrap();

        // Concurrent in-process launches on the same Launcher must admit only one.
        let (r1, r2) = tokio::join!(
            l1.launch(&profile, None, None, false),
            l1.launch(&profile, None, None, false)
        );
        let ok_count = usize::from(r1.is_ok()) + usize::from(r2.is_ok());
        assert_eq!(
            ok_count, 1,
            "expected exactly one launch to win: {r1:?} vs {r2:?}"
        );
        let err = r1.err().or_else(|| r2.err()).unwrap();
        assert!(matches!(err, LaunchError::AlreadyRunning), "got {err:?}");

        // A second Launcher sharing data_root sees the active flock lease and
        // refuses a duplicate launch.
        assert_eq!(l2.is_running(&profile.id).await, Some(true));
        let port = l1.debug_port(&profile.id).await.unwrap();
        assert_eq!(
            l2.running_ports().await.get(&profile.id).copied(),
            Some(port)
        );
        let err2 = l2.launch(&profile, None, None, false).await.unwrap_err();
        assert!(matches!(err2, LaunchError::AlreadyRunning), "got {err2:?}");

        // Once l1 stops the profile, its lease drops and l2 can launch cleanly.
        l1.stop(&profile.id).await.unwrap();
        assert_eq!(l2.is_running(&profile.id).await, None);
        let relaunched = l2.launch(&profile, None, None, false).await.unwrap();
        assert!(relaunched.debug_port >= 9222);
        l2.stop(&profile.id).await.unwrap();
    }
