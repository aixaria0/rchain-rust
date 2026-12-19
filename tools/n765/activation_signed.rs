#[test]
fn n765_signed_blocks_cross_boundary_on_an_independent_receiver() {
    use rchain_casper::genesis::contracts::Vault;
    use rchain_casper::interpreter_util::mk_term;
    use rchain_casper::validate::{block_hash, block_signature};
    use rchain_crypto::signatures::secp256k1::Secp256k1;
    use rchain_models::casper::protocol::casper_message::{BlockMessage, ChainDomain, DeployData, DeployDomain, SignedDeployData};
    use rchain_rholang::util::rev_address::RevAddress;

    std::thread::Builder::new()
        .stack_size(32 * 1024 * 1024)
        .spawn(|| {
            tokio::runtime::Builder::new_multi_thread()
                .worker_threads(2)
                .thread_stack_size(32 * 1024 * 1024)
                .enable_all()
                .build()
                .unwrap()
                .block_on(async {
                    let identity = ValidatorIdentity::from_hex(&"07".repeat(32)).unwrap();
                    let pos = ProofOfStake {
                        minimum_bond: NonNegI64::one(),
                        maximum_bond: NonNegI64::try_from(100).unwrap(),
                        validators: vec![GenesisValidator {
                            pk: identity.public_key.clone(),
                            stake: NonNegI64::try_from(100).unwrap(),
                        }],
                        epoch_length: 3,
                        quarantine_length: 3,
                        number_of_active_validators: 1,
                        executor_share: NonNegI64::zero(),
                        absence_slack: NonNegI64::zero(),
                        participation_grace: NonNegI64::zero(),
                        min_phlo_price: NonNegI64::zero(),
                        max_number_of_parents: 0,
                        dev_tax_vesting_blocks: NonNegI64::zero(),
                        pos_multi_sig_public_keys: Vec::new(),
                        pos_multi_sig_quorum: 1,
                        pos_vault_pub_key: String::new(),
                        developer_share: NonNegI64::zero(),
                        developer_reserve_public_keys: Vec::new(),
                        developer_reserve_quorum: 0,
                        liveness_absence_threshold: 0,
                        liveness_jail_after_boundaries: 0,
                        liveness_jail_epochs: 0,
                        liveness_vote_window: 0,
                        liveness_slash_severity: 0,
                    };
                    let config = Genesis {
                        sender: identity.public_key.clone(),
                        shard_id: "/root".to_string(),
                        block_number: 0,
                        proof_of_stake: pos,
                        registry: Registry { system_contract_pub_key: String::new() },
                        vaults: vec![Vault {
                            rev_address: RevAddress::from_public_key(&identity.public_key).unwrap(),
                            initial_balance: NonNegI64::try_from(1_000_000_000).unwrap(),
                        }],
                        dev_vesting: None,
                    };
                    let pos = build_pos_genesis(&config.proof_of_stake, None);
                    let source_rt = common::n765_build_runtime_manager(EffectMode::Sequential, false).await
                        .with_genesis_pos(pos.clone()).with_genesis_vaults(config.vaults.clone());
                    let peer_rt = common::n765_build_runtime_manager(EffectMode::Sequential, false).await
                        .with_genesis_pos(pos).with_genesis_vaults(config.vaults.clone());
                    assert!(!Arc::ptr_eq(source_rt.get_history_repo(), peer_rt.get_history_repo()));
                    let genesis = create_genesis_block(&identity, &config, &source_rt).await.unwrap();
                    let peer_genesis = create_genesis_block(&identity, &config, &peer_rt).await.unwrap();
                    assert_eq!(genesis.block_hash, peer_genesis.block_hash);
                    assert_eq!(genesis.post_state_hash, peer_genesis.post_state_hash);
                    let domain = ChainDomain::from_genesis_hash(&genesis.block_hash);
                    source_rt.set_chain_domain(domain.clone()).unwrap();
                    peer_rt.set_chain_domain(domain.clone()).unwrap();
                    async fn block_store() -> BlockStore {
                        let manager = InMemoryStoreManager::default();
                        Arc::new(database(&manager, "blocks", Arc::new(BlockHashCodec), Arc::new(BlockMessageCodec))
                            .await.unwrap())
                    }
                    let source = dag().await;
                    let peer = dag().await;
                    let source_store = block_store().await;
                    let peer_store = block_store().await;
                    for (dag, store, g) in [(&source, &source_store, genesis.clone()), (&peer, &peer_store, peer_genesis)] {
                        store.put(&[(g.block_hash, g.clone())]).await.unwrap();
                        insert_genesis(dag, g).await.unwrap();
                    }
                    let log: Arc<dyn Log> = Arc::new(NopLog);
                    let source_health = ShardHealth::new();
                    let peer_health = ShardHealth::new();
                    let creator = BlockCreator { id: identity, shard_id: "/root".to_string(), received_claims: None };
                    let index = |hash| {
                        let (d, s, r) = (&source, &source_store, &source_rt);
                        async move {
                            let meta = d.lookup(&hash).await?.unwrap();
                            BlockIndex::get_block_index(r, d, s, hash, Blake2b256Hash::from_byte_array(meta.fringe_state_hash.as_bytes())).await
                        }
                    };
                    let peer_index = |hash| {
                        let (d, s, r) = (&peer, &peer_store, &peer_rt);
                        async move {
                            let meta = d.lookup(&hash).await?.unwrap();
                            BlockIndex::get_block_index(r, d, s, hash, Blake2b256Hash::from_byte_array(meta.fringe_state_hash.as_bytes())).await
                        }
                    };
                    let literal = |s: &str| mk_term(s, &BTreeMap::new()).unwrap();
                    let mut tip = genesis.block_hash;
                    let mut previous = genesis.post_state_hash;
                    for h in 1i64..=11 {
                        let term = match h {
                            8 => Some(r#"for (@x <<- @"n765-old") { @"n765-a"!(x) } | for (@y <<- @"n765-old") { @"n765-b"!(y) }"#),
                            9 => Some(r#"@"n765-old"!(17) | for (@x <<- @"n765-new") { @"n765-c"!(x) } | for (@y <<- @"n765-new") { @"n765-d"!(y) }"#),
                            10 => Some(r#"@"n765-new"!(17)"#),
                            11 => Some(r#"for (@x <<- @"n765-new") { @"n765-later"!(x) }"#),
                            _ => None,
                        };
                        let deploy_ids = if let Some(term) = term {
                            let signed = SignedDeployData::sign(
                                DeployData {
                                    attachments: Vec::new(), term: term.to_string(), timestamp: h,
                                    phlo_price: 1, phlo_limit: 500_000, valid_after_block_number: h - 1,
                                    shard_id: "/root".to_string(),
                                },
                                &Secp256k1, &creator.id.private_key, DeployDomain::Chain(domain.clone()),
                            ).expect("sign fixture deploy");
                            let id = signed.sig.clone();
                            source.add_deploy(signed).await.expect("admit fixture deploy");
                            vec![id]
                        } else { Vec::new() };

                        BlockIndex::prune_cache(&[tip]);
                        let pre = get_pre_state_for_parents(&source, &source_store, &source_rt,
                            &BTreeSet::from([tip]), &index, None).await.unwrap();
                        assert_eq!(pre.pre_state_hash.as_bytes(), previous.as_bytes());
                        let result = creator.create(&source_rt, &source, &pre, &deploy_ids,
                            &BTreeMap::new(), true, false, None).await.expect("propose");
                        let BlockCreatorResult::Created(block) = result else { panic!("no block at {h}"); };
                        assert_eq!(i64::from(block.block_number), h);
                        assert_eq!(block.version, if h < 10 { 1 } else { 2 });
                        assert_eq!(block.state.deploys.len(), deploy_ids.len());
                        for (processed, id) in block.state.deploys.iter().zip(deploy_ids.iter()) {
                            assert_eq!(&processed.deploy.sig, id);
                            assert!(!processed.is_failed, "fixture deploy failed at {h}");
                        }
                        let source_meta = validate(&source, &source_store, &source_rt, &block,
                            "/root", 0, 0, &index, &log, &source_health).await.expect("local validation");
                        assert!(!source_meta.validation_failed);
                        let received = BlockMessage::from_proto(&block.to_proto()).expect("wire-shaped block");
                        assert!(block_hash(&received));
                        assert!(block_signature(&received));
                        assert_eq!(received.pre_state_hash, previous);

                        // The block index cache is process-global: never let the receiver borrow
                        // an index populated by the sender's history before validating.
                        BlockIndex::prune_cache(&[tip, received.block_hash]);
                        assert!(peer.lookup(&received.block_hash).await.unwrap().is_none());
                        assert!(peer_rt.load_native_changes(received.post_state_hash.as_bytes(),
                            received.sender.as_bytes(), i64::from(received.seq_num)).await.unwrap().is_none());
                        let received_meta = validate(&peer, &peer_store, &peer_rt, &received,
                            "/root", 0, 0, &peer_index, &log, &peer_health).await.expect("independent peer validation");
                        assert!(!received_meta.validation_failed, "receiver rejected block {h}");
                        assert_eq!(received_meta.fringe_state_hash, source_meta.fringe_state_hash);
                        let received_root = received.post_state_hash;
                        let value = literal("17");
                        let channels: &[&str] = match h {
                            9 => &[r#""n765-a""#, r#""n765-b""#],
                            10 => &[r#""n765-c""#, r#""n765-d""#],
                            11 => &[r#""n765-later""#],
                            _ => &[],
                        };
                        let mut observed = 0;
                        for name in channels {
                            let chan = literal(name);
                            let data = peer_rt.get_data(&received_root, &chan).await.unwrap();
                            assert_eq!(data, source_rt.get_data(&block.post_state_hash, &chan).await.unwrap());
                            assert!(data.len() <= 1 && data.iter().all(|d| d == &value));
                            observed += data.len();
                        }
                        if h >= 8 {
                            assert_eq!(observed, match h { 8 => 0, 9 | 11 => 1, 10 => 2, _ => unreachable!() });
                            let mut costs: Vec<_> = received.state.deploys.iter().map(|d| d.cost.cost).collect();
                            costs.sort_unstable();
                            println!("N765 ACTIVATION ROOT {h} {} {:?}", Blake2b256Hash::from_byte_array(received_root.as_bytes()).to_hex(), costs);
                            println!("N765 SIGNED PASS height={h} version={} readers={observed}", received.version);
                        }
                        tip = received.block_hash;
                        previous = received_root;
                        source_store.put(&[(tip, block.clone())]).await.unwrap();
                        source.insert(source_meta, block).await.unwrap();
                        peer_store.put(&[(tip, received.clone())]).await.unwrap();
                        peer.insert(received_meta, received).await.unwrap();
                    }
                });
        }).unwrap().join().unwrap();
}
