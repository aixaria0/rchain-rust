#[tokio::test]
async fn n765_dev_mode_preserves_waiting_and_replays() {
    use rchain_models::runtime::{BindPattern, ListParWithRandom, TaggedContinuation};
    use rchain_models::sorted::SortedProc;
    use rchain_rholang::runtime::{ReplayRhoRuntime, RhoRuntime};
    use rchain_rholang::storage::RhoMatch;
    use rchain_rspace::factory::create_history_repository;
    use rchain_rspace::hot_store::InMemHotStore;
    use rchain_rspace::replay_rspace::ReplayRSpace;
    use rchain_rspace::rspace::{JoinCleanupMode, RSpace};
    use rchain_shared::store_manager::InMemoryStoreManager;
    use std::sync::Arc;

    let manager = InMemoryStoreManager::default();
    let history = create_history_repository::<SortedProc, BindPattern, ListParWithRandom, TaggedContinuation>(
        &manager, "rspace",
    ).await.unwrap();
    let reader = history.get_history_reader(history.root()).await;
    let play = Arc::new(RSpace::new(
        history.clone(),
        Arc::new(InMemHotStore::new(reader.base())),
        Arc::new(RhoMatch),
    ).with_join_cleanup_mode(JoinCleanupMode::PreserveWaiting));
    let replay_space = Arc::new(ReplayRSpace::new(play.clone()));
    let play = RhoRuntime::create(play, history.clone(), SortedProc::default()).await.unwrap();
    let replay = ReplayRhoRuntime::create(replay_space, history, SortedProc::default()).await.unwrap();

    let rand = fixed_rand();
    let shared = chan("n765-old");
    let registered = play.evaluate(
        r#"for (@x <<- @"n765-old") { @"n765-a"!(x) } | for (@y <<- @"n765-old") { @"n765-b"!(y) }"#,
        &rand,
    ).await.unwrap();
    assert!(registered.succeeded(), "{:?}", registered.errors);
    assert_eq!(play.get_continuation_par(&[shared.clone()]).await.unwrap().len(), 2);
    let before = play.create_checkpoint().await.unwrap();

    let source = r#"@"n765-old"!(42)"#;
    let result = play.evaluate(source, &rand).await.unwrap();
    assert!(result.succeeded(), "{:?}", result.errors);
    let expected = vec![from_expr(Expr::GInt(42))];
    for name in ["n765-a", "n765-b", "n765-old"] {
        assert_eq!(play.get_data_par(&chan(name)).await.unwrap(), expected);
    }
    assert!(play.get_continuation_par(&[shared]).await.unwrap().is_empty());
    let after = play.create_checkpoint().await.unwrap();
    let legacy = std::env::var("N765_OLD_COMMITMENT").unwrap();
    let mut legacy_parts = legacy.split_whitespace();
    assert_eq!(legacy_parts.next(), Some(before.root.to_hex().as_str()));
    assert_ne!(legacy_parts.next(), Some(after.root.to_hex().as_str()));

    replay.reset(before.root).await.unwrap();
    replay.rig(after.log.clone()).await;
    let result = replay.evaluate(source, &rand).await.unwrap();
    assert!(result.succeeded(), "{:?}", result.errors);
    replay.check_replay_data().await.unwrap();
    assert_eq!(replay.create_checkpoint().await.unwrap().root, after.root);
    println!("N765 DEV FIXED PASS: two receipts, zero waiters, retained datum, same replay root");

    // The correction also applies to ordinary consuming readers. One subsequent publish
    // must reach each waiter without treating either message as a retained peek.
    let linear = chan("n765-linear");
    let registered = play.evaluate(
        r#"for (@x <- @"n765-linear") { @"n765-linear-a"!(x) } | for (@y <- @"n765-linear") { @"n765-linear-b"!(y) }"#,
        &rand,
    ).await.unwrap();
    assert!(registered.succeeded(), "{:?}", registered.errors);
    let mut previous = play.create_checkpoint().await.unwrap().root;
    for (source, waiting) in [(r#"@"n765-linear"!(17)"#, 1), (r#"@"n765-linear"!(23)"#, 0)] {
        let result = play.evaluate(source, &rand).await.unwrap();
        assert!(result.succeeded(), "{:?}", result.errors);
        assert!(play.get_data_par(&linear).await.unwrap().is_empty());
        assert_eq!(play.get_continuation_par(&[linear.clone()]).await.unwrap().len(), waiting);
        let point = play.create_checkpoint().await.unwrap();
        replay.reset(previous).await.unwrap();
        replay.rig(point.log.clone()).await;
        let result = replay.evaluate(source, &rand).await.unwrap();
        assert!(result.succeeded(), "{:?}", result.errors);
        replay.check_replay_data().await.unwrap();
        assert_eq!(replay.create_checkpoint().await.unwrap().root, point.root);
        previous = point.root;
    }
    let a = play.get_data_par(&chan("n765-linear-a")).await.unwrap();
    let b = play.get_data_par(&chan("n765-linear-b")).await.unwrap();
    assert_eq!((a.len(), b.len()), (1, 1));
    let v17 = from_expr(Expr::GInt(17));
    let v23 = from_expr(Expr::GInt(23));
    assert!((a[0] == v17 && b[0] == v23) || (a[0] == v23 && b[0] == v17));
    println!("N765 DEV LINEAR PASS: two consumed messages, two receipts, same replay roots");
}
