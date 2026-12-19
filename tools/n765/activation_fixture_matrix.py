"""Adapt already qualified synthetic fixtures to the candidate's real release routing."""
from pathlib import Path
p=Path("tools/n765/activation_signed.rs")
s=p.read_text()
old="""                    let source_rt = common::n765_build_runtime_manager(EffectMode::Sequential, false).await
                        .with_genesis_pos(pos.clone()).with_genesis_vaults(config.vaults.clone());"""
new="""                    let mode = match std::env::var("N765_SCHEDULER").unwrap().as_str() {
                        "dfs" => EffectMode::Sequential,
                        "gate" => EffectMode::Gate,
                        "fork-join" => EffectMode::ForkJoin,
                        "relaxed-validated" => EffectMode::RelaxedValidated,
                        other => panic!("unexpected scheduler {other}"),
                    };
                    let batch = std::env::var("N765_BATCH").unwrap() == "1";
                    let source_rt = common::n765_build_runtime_manager(mode, false).await
                        .with_batch_policy(rchain_casper::runtime_manager::BatchPolicy {
                            enabled: batch, verify: true, max_batch: 4,
                        })
                        .with_genesis_pos(pos.clone()).with_genesis_vaults(config.vaults.clone());
                    println!("N765 ACTIVATION CONFIG scheduler={mode:?} verify_batch={batch}");"""
assert s.count(old)==1
s=s.replace(old,new)
old="let identity = ValidatorIdentity::from_hex(&\"07\".repeat(32)).unwrap();"
assert s.count(old)==1
s=s.replace(old,old+'\n                    let second = ValidatorIdentity::from_hex(&"08".repeat(32)).unwrap();')
old="initial_balance: NonNegI64::try_from(1_000_000_000).unwrap(),\n                        }],"
assert s.count(old)==1
s=s.replace(old,"""initial_balance: NonNegI64::try_from(1_000_000_000).unwrap(),
                        }, Vault {
                            rev_address: RevAddress::from_public_key(&second.public_key).unwrap(),
                            initial_balance: NonNegI64::try_from(1_000_000_000).unwrap(),
                        }],""")
old="                        let deploy_ids = if let Some(term) = term {"
assert s.count(old)==1
s=s.replace(old,old.replace("let deploy_ids","let mut deploy_ids"))
old="                        BlockIndex::prune_cache(&[tip]);"
assert s.count(old)==1
s=s.replace(old,"""                        if h == 10 {
                            let companion = SignedDeployData::sign(DeployData {
                                attachments: Vec::new(),
                                term: r#"@"n765-batch-companion"!(99) | new ex1 in { for (@a <<- ex1) { @"n765-signed-a"!(1) } | for (@a <<- ex1) { @"n765-signed-b"!(2) } | new n in { ex1!(*n) } }"#.to_string(),
                                timestamp: h,
                                phlo_price: 1,
                                phlo_limit: 500_000,
                                valid_after_block_number: h - 1,
                                shard_id: "/root".to_string(),
                            }, &Secp256k1, &second.private_key, DeployDomain::Chain(domain.clone())).unwrap();
                            deploy_ids.push(companion.sig.clone());
                            source.add_deploy(companion).await.expect("admit second deploy");
                        }

                        BlockIndex::prune_cache(&[tip]);""")
old="""                        for (processed, id) in block.state.deploys.iter().zip(deploy_ids.iter()) {
                            assert_eq!(&processed.deploy.sig, id);
                            assert!(!processed.is_failed, "fixture deploy failed at {h}");
                        }"""
assert s.count(old)==1
s=s.replace(old,"""                        let ids: BTreeSet<_> = block.state.deploys.iter().map(|d| d.deploy.sig.clone()).collect();
                        assert_eq!(ids, deploy_ids.into_iter().collect());
                        assert!(block.state.deploys.iter().all(|d| !d.is_failed), "fixture deploy failed at {h}");""")
old="                        if h >= 8 {"
assert s.count(old)==1
s=s.replace(old,"""                        if h == 10 {
                            assert_eq!(peer_rt.get_data(&received_root, &literal(r#""n765-batch-companion""#)).await.unwrap(), vec![literal("99")]);
                            assert_eq!(peer_rt.get_data(&received_root, &literal(r#""n765-signed-a""#)).await.unwrap(), vec![literal("1")]);
                            assert_eq!(peer_rt.get_data(&received_root, &literal(r#""n765-signed-b""#)).await.unwrap(), vec![literal("2")]);
                        }
                        if h >= 8 {""")
p.write_text(s)

p=Path("tools/n765/activation_sidecar.rs")
s=p.read_text().replace("use rchain_casper::runtime_manager::n765_version_at;", "use rchain_models::block_version::version_at;")
s=s.replace("n765_version_at(height)", "version_at(height)").replace(".n765_fork_block_replay(", ".fork_block_replay_runtime(")
p.write_text(s)
