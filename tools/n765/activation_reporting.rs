#[tokio::test]
async fn n765_reporter_replays_real_boundary_cleanup() {
    use rchain_casper::interpreter_util::mk_term;
    use rchain_casper::runtime_manager::join_cleanup_mode_at;
    use rchain_models::block_version::{version_at, SCHEDULE};

    let (rm, manager) = build_runtime_and_manager().await;
    let rand = Blake2b512Random::from_init(&[0u8; 32]);
    let (_, mut pre, _) = rm.compute_genesis(
        &[], &rand, BlockData::empty(), &PosGenesis::default(), &[seeded_vault()],
    ).await.unwrap();
    let boundary = SCHEDULE[1].from_height;
    let fringe = fringe_state(1);
    for (height, source) in [
        (boundary - 1, r#"for (@x <<- @"n765-report") { @"n765-report-a"!(x) } | for (@y <<- @"n765-report") { @"n765-report-b"!(y) }"#),
        (boundary, r#"@"n765-report"!(17)"#),
    ] {
        let mut block = block_shell();
        block.block_number = height.try_into().unwrap();
        block.seq_num = height.try_into().unwrap();
        block.version = version_at(height);
        block.pre_state_hash = StateHash::new(*pre.as_bytes());
        let rng = BlockRandomSeed::random_generator_from_block(&block).unwrap();
        let (post, user, sys) = rm.compute_state(
            &pre, &[deploy(source)], &[], &rng, BlockData::from_block(&block), &fringe,
        ).await.unwrap();
        assert!(user[0].eval_result.succeeded(), "{:?}", user[0].eval_result.errors);
        block.post_state_hash = StateHash::new(*post.as_bytes());
        block.state = RholangState {
            deploys: user.into_iter().map(|r| r.deploy).collect(),
            system_deploys: sys.into_iter().map(|r| r.deploy).collect(),
        };
        let reporter = rho_reporter(
            { let manager = manager.clone(); move |block_height| {
                let manager = manager.clone();
                async move { create_reporting_rspace_with_cleanup(&*manager, join_cleanup_mode_at(block_height)).await }
            }},
            SortedProc::default(),
            move |_| async move { Ok((fringe, BTreeMap::new(), BTreeSet::new())) },
        );
        let report = reporter.trace(block.clone()).await.expect("height-selected reporting replay");
        assert_eq!(report.post_state_hash, block.post_state_hash);
        if height == boundary {
            let expected = vec![mk_term("17", &BTreeMap::new()).unwrap()];
            for label in [r#""n765-report-a""#, r#""n765-report-b""#] {
                let channel = mk_term(label, &BTreeMap::new()).unwrap();
                assert_eq!(rm.get_data(&block.post_state_hash, &channel).await.unwrap(), expected);
            }
            println!("N765 ACTIVATION REPORTING PASS");
        }
        pre = post;
    }
}
