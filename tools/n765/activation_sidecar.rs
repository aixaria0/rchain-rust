#[tokio::test]
async fn n765_casper_checkpoint_replay_and_sidecar_boundary() {
    use rchain_casper::block_status::BlockStatus;
    use rchain_casper::interpreter_util::{compute_deploys_checkpoint, mk_term, replay_block};
    use rchain_casper::runtime_manager::n765_version_at;
    use rchain_casper::validate::block_version;
    use rchain_rholang::merging::encode_mergeable_key;

    let _cache_guard = CACHE_TEST_LOCK.lock().unpoison();
    let rm = common::build_runtime_manager().await;
    let genesis_rng = Blake2b512Random::from_init(&[0u8; 32]);
    let (_, mut pre, _) = rm
        .compute_genesis(
            &[], &genesis_rng, BlockData::empty(), &PosGenesis::default(), &[seeded_vault()],
        )
        .await
        .expect("fixture genesis");
    let store: BlockStore = Arc::new(KeyValueTypedStoreCodec::new(
        Arc::new(tokio::sync::Mutex::new(Box::new(InMemoryKeyValueStore::default()))),
        Arc::new(BlockHashCodec),
        Arc::new(BlockMessageCodec),
    ));
    let dag = build_dag().await;
    let keys: [(&str, &str, &str); 2] = [
        (r#""n765-stream""#, r#""n765-a""#, r#""n765-b""#),
        (r#""n765-stream2""#, r#""n765-c""#, r#""n765-d""#),
    ];
    let literal = |s: &str| mk_term(s, &BTreeMap::new()).expect("literal");
    for (height, source, check) in [
        (8i64, r#"for (@x <<- @"n765-stream") { @"n765-a"!(x) } | for (@y <<- @"n765-stream") { @"n765-b"!(y) }"#, None),
        (9, r#"@"n765-stream"!(17) | for (@x <<- @"n765-stream2") { @"n765-c"!(x) } | for (@y <<- @"n765-stream2") { @"n765-d"!(y) }"#, Some((0, 1))),
        (10, r#"@"n765-stream2"!(17)"#, Some((1, 2))),
        (11, r#"for (@x <<- @"n765-stream2") { @"n765-later"!(x) }"#, None),
    ] {
        let mut block = block_shell();
        block.block_number = height.try_into().unwrap();
        block.seq_num = height.try_into().unwrap();
        block.block_hash = BlockHash::new([height as u8; 32]);
        block.version = n765_version_at(height);
        assert_eq!(block.version, if height < 10 { 1 } else { 2 });
        assert!(matches!(block_version(&block), BlockStatus::Valid));
        let mut wrong = block.clone();
        wrong.version = 3 - block.version;
        assert!(matches!(block_version(&wrong), BlockStatus::InvalidVersion));

        block.pre_state_hash = StateHash::new(*pre.as_bytes());
        let rng = BlockRandomSeed::random_generator_from_block(&block).expect("fixture seed");
        let fringe = fringe_state(1);
        let (post, user, system) = compute_deploys_checkpoint(
            &rm, &[deploy(source)], &[], &rng, BlockData::from_block(&block), &pre, &fringe, None,
        )
        .await
        .expect("Casper proposer checkpoint");
        assert!(user[0].eval_result.succeeded(), "{:?}", user[0].eval_result.errors);
        block.post_state_hash = StateHash::new(*post.as_bytes());
        block.state = RholangState {
            deploys: user.into_iter().map(|r| r.deploy).collect(),
            system_deploys: system.into_iter().map(|r| r.deploy).collect(),
        };

        // Observe receipts on a historical fork, not on the mutable proposer runtime.
        if let Some((i, expected)) = check {
            let (stream, a, b) = keys[i];
            let da = rm.get_data(&block.post_state_hash, &literal(a)).await.unwrap();
            let db = rm.get_data(&block.post_state_hash, &literal(b)).await.unwrap();
            let value = literal("17");
            assert!(da.len() <= 1 && db.len() <= 1);
            assert!(da.iter().chain(db.iter()).all(|d| d == &value));
            assert_eq!(da.len() + db.len(), expected, "number of readers delivered");
            assert_eq!(rm.get_data(&block.post_state_hash, &literal(stream)).await.unwrap(), vec![value]);
        }
        if height == 11 {
            assert_eq!(rm.get_data(&block.post_state_hash, &literal(r#""n765-later""#)).await.unwrap(), vec![literal("17")]);
        }

        let seq = i64::from(block.seq_num);
        let sender = block.sender.as_bytes();
        let key = encode_mergeable_key(&post, sender, seq);
        assert_eq!(rm.get_mergeable_store().delete(&[key.clone()]).await.unwrap(), 1);
        assert_eq!(rm.get_native_changes_store().delete(&[key]).await.unwrap(), 1);
        assert!(rm.load_native_changes(post.as_bytes(), sender, seq).await.unwrap().is_none());
        assert!(rm.load_mergeable_channels(post.as_bytes(), sender, seq).await.is_err());
        store.put(&[(block.block_hash, block.clone())]).await.unwrap();
        BlockIndex::prune_cache(&[block.block_hash]);
        let index = BlockIndex::get_block_index(&rm, &*dag, &store, block.block_hash, fringe)
            .await
            .expect("reconstruct missing sidecars using block height");
        assert_eq!(index.block_hash, block.block_hash);
        assert!(rm.load_native_changes(post.as_bytes(), sender, seq).await.unwrap().is_some());
        assert!(rm.load_mergeable_channels(post.as_bytes(), sender, seq).await.is_ok());

        let replay = rm.n765_fork_block_replay(pre, block.block_number).await.unwrap();
        let validated = replay_block(
            &rm, &replay, &block, &fringe, &BTreeMap::new(), &BTreeSet::new(), &rng,
        )
        .await
        .expect("Casper validation replay");
        assert_eq!(validated, post);
        if height == 10 {
            let wrong_mode = rm.fork_replay_runtime(pre).await.unwrap();
            let legacy = replay_block(
                &rm, &wrong_mode, &block, &fringe, &BTreeMap::new(), &BTreeSet::new(), &rng,
            )
            .await;
            assert!(legacy.map_or(true, |root| root != post), "mode control must be observable");
        }
        println!("N765 CASPER PASS height={height} version={}", block.version);
        pre = post;
    }
}
