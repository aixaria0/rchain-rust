fn n765_spawn_loopback(
    dir: &Path,
    log: &Path,
    p: &[u16],
    bootstrap: &str,
    leader: Option<(&Path, &Path, &Path)>,
    join: Option<(&Path, &str, &Path, &Path)>,
    leader_pin: Option<&str>,
) -> ChildGuard {
    assert!(bootstrap.contains("@127.0.0.1?"));
    let file = std::fs::File::create(log).unwrap();
    let mut command = Command::new(env!("CARGO_BIN_EXE_rnode"));
    command.args(["run", "--dev-mode", "--no-upnp", "--no-attest-on-new-blocks",
        "--allow-under-minimum", "--host", "127.0.0.1", "--api-host", "127.0.0.1",
        "--thread-pool-size", "2", "--bootstrap", bootstrap])
        .arg("--data-dir").arg(dir);
    for (flag, port) in ["--api-port-http", "--api-port-admin-http", "--api-port-grpc-internal",
        "--protocol-port", "--discovery-port", "--api-port-grpc-external"].into_iter().zip(p) {
        command.arg(flag).arg(port.to_string());
    }
    if let Some((bonds, wallets, key)) = leader {
        command.args(["-s", "--accept-under-minimum-risk"])
            .arg("--bonds-file").arg(bonds).arg("--wallets-file").arg(wallets)
            .arg("--validator-private-key-path").arg(key);
    }
    if let Some((config, pin, bonds, wallets)) = join {
        command.arg("--config-file").arg(config)
            .arg("--expected-genesis-hash").arg(pin)
            .arg("--bonds-file").arg(bonds).arg("--wallets-file").arg(wallets);
    }
    if let Some(pin) = leader_pin { command.arg("--expected-genesis-hash").arg(pin); }
    command.stdout(Stdio::from(file.try_clone().unwrap())).stderr(Stdio::from(file));
    ChildGuard(Some(command.spawn().expect("spawn isolated rnode")))
}

// Copy only closed LMDB data files from the disposable sender. Never copy lock files,
// TLS identities, validator keys, or the observer's configuration.
fn n765_seed_store(src: &Path, dst: &Path) -> usize {
    let mut copied = 0;
    for entry in std::fs::read_dir(src).unwrap() {
        let entry = entry.unwrap();
        let kind = entry.file_type().unwrap();
        let to = dst.join(entry.file_name());
        if kind.is_dir() {
            std::fs::create_dir_all(&to).unwrap();
            copied += n765_seed_store(&entry.path(), &to);
        } else if kind.is_file() && entry.file_name() == "data.mdb" {
            assert!(!to.exists(), "only a fresh receiver may be seeded");
            std::fs::copy(entry.path(), to).unwrap();
            copied += 1;
        }
    }
    copied
}

async fn n765_wait_http(client: &reqwest::Client, base: &str, node: &mut ChildGuard, log: &Path) {
    let end = tokio::time::Instant::now() + Duration::from_secs(60);
    loop {
        if let Some(status) = node.exited() {
            panic!("node exited ({status}) at {base}: {}", node_log_tail(log));
        }
        if let Ok(resp) = client.get(format!("{base}/version")).send().await {
            if resp.status().is_success() { return; }
        }
        assert!(tokio::time::Instant::now() < end, "no HTTP at {base}: {}", node_log_tail(log));
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn n765_at_height(
    client: &reqwest::Client, base: &str, h: i64, node: &mut ChildGuard, log: &Path,
) -> Value {
    let end = tokio::time::Instant::now() + Duration::from_secs(100);
    loop {
        if let Some(status) = node.exited() {
            panic!("node exited ({status}) before height {h}: {}", node_log_tail(log));
        }
        if let Ok(resp) = client.get(format!("{base}/api/blocks")).send().await {
            if let Ok(Value::Array(rows)) = resp.error_for_status().expect("block API").json::<Value>().await {
                let found: Vec<_> = rows.into_iter().filter(|b| b["blockNumber"].as_i64() == Some(h)).collect();
                assert!(found.len() <= 1, "unexpected branch at height {h}");
                if let Some(b) = found.into_iter().next() {
                    return b;
                }
            }
        }
        assert!(tokio::time::Instant::now() < end, "no block {h} at {base}: {}", node_log_tail(log));
        tokio::time::sleep(Duration::from_millis(250)).await;
    }
}

async fn n765_values(client: &reqwest::Client, base: &str, hash: &str, name: &str) -> Vec<i64> {
    let resp = client.post(format!("{base}/api/v1/data-at-name-by-block-hash"))
        .json(&json!({"name":{"ExprString":{"data":name}},"blockHash":hash,"usePreStateHash":false}))
        .send().await.unwrap();
    let status = resp.status();
    let data: Value = resp.json().await.unwrap();
    assert!(status.is_success(), "state read {name} at {hash}: {status} {data}");
    assert_eq!(data["block"]["blockHash"].as_str(), Some(hash));
    data["expr"].as_array().expect("expression list").iter()
        .map(|x| x["ExprInt"]["data"].as_i64().expect("integer fixture output")).collect()
}

#[test]
fn n765_loopback_peer_restarts_before_synthetic_boundary() {
    use rchain_casper::protocol::client::{DeployService, GrpcDeployService, GrpcProposeService, ProposeService};
    use rchain_comm::peer_node::PeerNode;
    use rchain_crypto::{private_key::PrivateKey, signatures::secp256k1::Secp256k1};
    use rchain_models::casper::protocol::casper_message::{ChainDomain, DeployData, DeployDomain, SignedDeployData};
    use rchain_node::runtime::node_environment;
    use rchain_shared::{base16, refined::Port};

    common::test_runtime().block_on(async {
        let ad = common::temp_dir("n765-producer");
        let bd = common::temp_dir("n765-receiver");
        let ports = common::free_ports(12);
        let (ap, bp) = ports.split_at(6);
        let conf = common::deploy_conf(&ad, &[ap[0], ap[1], ap[2], ap[3], ap[5]]);
        let identity = node_environment::create(&conf).unwrap();
        let mut uri = PeerNode::from(identity.clone(), "127.0.0.1".into(), Port::new(ap[3]), Port::new(ap[4])).to_address();
        let fixture = &conf.casper.shards.primary().genesis_block_data;
        let (bonds, wallets) = (Path::new(&fixture.bonds_file), Path::new(&fixture.wallets_file));
        let peer_bonds = bd.join("bonds.txt");
        let peer_wallets = bd.join("wallets.txt");
        std::fs::copy(bonds, &peer_bonds).unwrap();
        std::fs::copy(wallets, &peer_wallets).unwrap();
        let key = ad.join("fixture-validator.hex");
        std::fs::write(&key, common::VALIDATOR_PRIV_HEX).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&key, std::fs::Permissions::from_mode(0o600)).unwrap();
        }
        let client = reqwest::Client::builder().timeout(Duration::from_secs(10)).build().unwrap();
        let mut a = format!("http://127.0.0.1:{}", ap[0]);
        let b = format!("http://127.0.0.1:{}", bp[0]);
        let mut alog = ad.join("producer-first.log");
        let blog = bd.join("receiver-first.log");
        let rlog = bd.join("receiver-restarted.log");
        let peer_config = bd.join("fixture.conf");
        std::fs::write(&peer_config, format!("casper.checkpoint-source = \"{a}\"\n")).unwrap();
        let mut producer = n765_spawn_loopback(&ad, &alog, ap, &uri, Some((bonds, wallets, &key)), None, None);
        n765_wait_http(&client, &a, &mut producer, &alog).await;
        let pin = genesis_hash(&client, &a, &mut producer, &alog).await;
        let domain = ChainDomain::from_hex(&pin).unwrap();
        let pk = PrivateKey::new(base16::decode(common::VALIDATOR_PRIV_HEX).unwrap());
        let mut deploy = GrpcDeployService::connect("127.0.0.1", i32::from(ap[5]), 16 * 1024 * 1024).await.unwrap();
        let mut propose = GrpcProposeService::connect("127.0.0.1", i32::from(ap[2]), 16 * 1024 * 1024).await.unwrap();
        let observer_config = Some((&*peer_config, pin.as_str(), &*peer_bonds, &*peer_wallets));
        let mut observer = None;
        let mut last_root = String::new();

        for h in 1..=11 {
            let text = match h {
                8 => r#"for (@x <<- @"n765-old") { @"n765-a"!(x) } | for (@y <<- @"n765-old") { @"n765-b"!(y) }"#,
                9 => r#"@"n765-old"!(17) | for (@x <<- @"n765-new") { @"n765-c"!(x) } | for (@y <<- @"n765-new") { @"n765-d"!(y) }"#,
                10 => r#"@"n765-new"!(17)"#,
                11 => r#"for (@x <<- @"n765-new") { @"n765-later"!(x) }"#,
                _ => r#"@"n765-fill"!(0)"#,
            };
            let signed = SignedDeployData::sign(DeployData {
                attachments: Vec::new(), term: text.to_string(),
                timestamp: std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).unwrap().as_millis() as i64,
                phlo_price: 1, phlo_limit: 500_000, valid_after_block_number: h - 1, shard_id: "/root".into(),
            }, &Secp256k1, &pk, DeployDomain::Chain(domain.clone())).unwrap();
            let id = base16::encode(&signed.sig);
            deploy.deploy(&signed).await.expect("admit fixture deploy");
            propose.propose(false).await.expect("propose fixture block");
            assert_eq!(wait_deploy_block(&client, &a, &id).await, h);
            let ab = n765_at_height(&client, &a, h, &mut producer, &alog).await;
            let block_hash = ab["blockHash"].as_str().expect("block hash");
            let root = ab["postStateHash"].as_str().expect("post-state root");
            assert!(!root.is_empty());
            assert_eq!(ab["version"].as_i64(), Some(if h < 10 { 1 } else { 2 }));
            if !last_root.is_empty() {
                assert_eq!(ab["preStateHash"].as_str(), Some(last_root.as_str()));
            }

            // Seed at height 3, before the #765 probe. This tests live communication and
            // restart, not how a fresh observer obtains a checkpoint certificate.
            if h == 3 {
                drop(producer);
                let copied = n765_seed_store(&ad, &bd);
                assert!(copied > 0, "offline seed must contain real databases");
                println!("N765 LOOPBACK copied {copied} offline databases");
                let restart_ports = common::free_ports(6);
                a = format!("http://127.0.0.1:{}", restart_ports[0]);
                uri = PeerNode::from(identity.clone(), "127.0.0.1".into(), Port::new(restart_ports[3]), Port::new(restart_ports[4])).to_address();
                std::fs::write(&peer_config, format!("casper.checkpoint-source = \"{a}\"\n")).unwrap();
                alog = ad.join("producer-restarted.log");
                producer = n765_spawn_loopback(&ad, &alog, &restart_ports, &uri, Some((bonds, wallets, &key)), None, Some(&pin));
                n765_wait_http(&client, &a, &mut producer, &alog).await;
                assert_eq!(genesis_hash(&client, &a, &mut producer, &alog).await, pin);
                deploy = GrpcDeployService::connect("127.0.0.1", i32::from(restart_ports[5]), 16 * 1024 * 1024).await.unwrap();
                propose = GrpcProposeService::connect("127.0.0.1", i32::from(restart_ports[2]), 16 * 1024 * 1024).await.unwrap();
                let mut peer = n765_spawn_loopback(&bd, &blog, bp, &uri, None, observer_config, None);
                n765_wait_http(&client, &b, &mut peer, &blog).await;
                assert_eq!(genesis_hash(&client, &b, &mut peer, &blog).await, pin);
                let seeded = n765_at_height(&client, &b, 3, &mut peer, &blog).await;
                assert_eq!(seeded["blockHash"].as_str(), Some(block_hash));
                assert_eq!(seeded["postStateHash"].as_str(), Some(root));
                observer = Some(peer);
                println!("N765 LOOPBACK seeded height=3 databases={copied}");
            }
            if h >= 4 {
                let active_log = if h >= 10 { &rlog } else { &blog };
                let bb = n765_at_height(&client, &b, h, observer.as_mut().unwrap(), active_log).await;
                assert_eq!(bb["blockHash"].as_str(), Some(block_hash));
                assert_eq!(bb["postStateHash"].as_str(), Some(root));
                assert_eq!(bb["version"], ab["version"]);
                let (names, expected): (&[&str], usize) = match h {
                    9 => (&["n765-a", "n765-b"], 1),
                    10 => (&["n765-c", "n765-d"], 2),
                    11 => (&["n765-later", "n765-new"], 2),
                    _ => (&[], 0),
                };
                let mut n = 0;
                for name in names {
                    let pd = n765_values(&client, &a, block_hash, name).await;
                    let rd = n765_values(&client, &b, block_hash, name).await;
                    assert_eq!(pd, rd);
                    assert!(rd.len() <= 1 && rd.iter().all(|v| *v == 17));
                    n += rd.len();
                }
                assert_eq!(n, expected);
                if h >= 8 { println!("N765 LOOPBACK PASS height={h} observations={n}"); }
            }

            last_root.clear();
            last_root.push_str(root);
            if h == 9 {
                let pid = observer.as_ref().unwrap().0.as_ref().unwrap().id();
                let boot = get_json(&client, &format!("{b}/health")).await["bootId"].as_str().unwrap().to_string();
                drop(observer.take());
                let mut restarted = n765_spawn_loopback(&bd, &rlog, bp, &uri, None, observer_config, None);
                assert_ne!(restarted.0.as_ref().unwrap().id(), pid);
                n765_wait_http(&client, &b, &mut restarted, &rlog).await;
                let new_boot = get_json(&client, &format!("{b}/health")).await["bootId"].as_str().unwrap().to_string();
                assert_ne!(boot, new_boot);
                assert_eq!(genesis_hash(&client, &b, &mut restarted, &rlog).await, pin);
                let recovered = n765_at_height(&client, &b, 9, &mut restarted, &rlog).await;
                assert_eq!(recovered["blockHash"].as_str(), Some(block_hash));
                assert_eq!(recovered["postStateHash"].as_str(), Some(last_root.as_str()));
                // Freeze the test inputs: height 10 has not yet been submitted on the producer.
                println!("N765 LOOPBACK RESTART same directory, new process, same height 9 root");
                observer = Some(restarted);
            }
        }
        drop(observer);
        drop(producer);
        let _ = std::fs::remove_dir_all(ad);
        let _ = std::fs::remove_dir_all(bd);
    });
}
