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
}
