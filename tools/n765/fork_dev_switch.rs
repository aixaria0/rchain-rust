#[tokio::test]
async fn n765_dev_switch_from_legacy_checkpoint_preserves_fresh_waiters() {
    use rchain_models::runtime::{BindPattern, ListParWithRandom, TaggedContinuation};
    use rchain_models::sorted::SortedProc;
    use rchain_rholang::runtime::{ReplayRhoRuntime, RhoRuntime};
    use rchain_rholang::storage::{RhoHistoryRepository, RhoMatch};
    use rchain_rspace::factory::create_history_repository;
    use rchain_rspace::hot_store::InMemHotStore;
    use rchain_rspace::replay_rspace::ReplayRSpace;
    use rchain_rspace::rspace::{JoinCleanupMode, RSpace};
    use rchain_shared::store_manager::InMemoryStoreManager;
    use std::sync::Arc;

    async fn pair(history: RhoHistoryRepository, mode: JoinCleanupMode) -> (RhoRuntime, ReplayRhoRuntime) {
        let reader = history.get_history_reader(history.root()).await;
        let space = Arc::new(RSpace::new(
            history.clone(), Arc::new(InMemHotStore::new(reader.base())), Arc::new(RhoMatch),
        ).with_join_cleanup_mode(mode));
        let replay = Arc::new(ReplayRSpace::new(space.clone()));
        (
            RhoRuntime::create(space, history.clone(), SortedProc::default()).await.unwrap(),
            ReplayRhoRuntime::create(replay, history, SortedProc::default()).await.unwrap(),
        )
    }

    let manager = InMemoryStoreManager::default();
    let history = create_history_repository::<SortedProc, BindPattern, ListParWithRandom, TaggedContinuation>(
        &manager, "rspace",
    ).await.unwrap();
    let (old, old_replay) = pair(history.clone(), JoinCleanupMode::Legacy).await;
    let initial = old.create_checkpoint().await.unwrap().root;
    let rand = fixed_rand();
    let earlier = [
        r#"for (@x <<- @"n765-sw-old") { @"n765-sw-la"!(x) } | for (@y <<- @"n765-sw-old") { @"n765-sw-lb"!(y) }"#,
        r#"@"n765-sw-old"!(11)"#,
        r#"for (@x <<- @"n765-sw-fresh") { @"n765-sw-na"!(x) } | for (@y <<- @"n765-sw-fresh") { @"n765-sw-nb"!(y) }"#,
    ];
    let mut prefix = Vec::new();
    for term in earlier {
        let result = old.evaluate(term, &rand).await.unwrap();
        assert!(result.succeeded(), "{:?}", result.errors);
        prefix.push((term, old.create_checkpoint().await.unwrap(), result.cost.value));
    }
    let old_name = chan("n765-sw-old");
    let new_name = chan("n765-sw-fresh");
    assert_eq!(old.get_continuation_par(&[old_name.clone()]).await.unwrap().len(), 1);
    assert_eq!(old.get_continuation_par(&[new_name.clone()]).await.unwrap().len(), 2);
    let boundary = prefix.last().unwrap().1.root;

    let (fixed, _) = pair(history.clone(), JoinCleanupMode::PreserveWaiting).await;
    fixed.reset(boundary).await.unwrap();
    let mut suffix = Vec::new();
    for term in [r#"@"n765-sw-fresh"!(23)"#, r#"for (@x <<- @"n765-sw-fresh") { @"n765-sw-later"!(x) }"#] {
        let result = fixed.evaluate(term, &rand).await.unwrap();
        assert!(result.succeeded(), "{:?}", result.errors);
        suffix.push((term, fixed.create_checkpoint().await.unwrap(), result.cost.value));
    }
    let expected = vec![from_expr(Expr::GInt(23))];
    for name in ["n765-sw-na", "n765-sw-nb", "n765-sw-later", "n765-sw-fresh"] {
        assert_eq!(fixed.get_data_par(&chan(name)).await.unwrap(), expected);
    }
    assert!(fixed.get_continuation_par(&[new_name]).await.unwrap().is_empty());
    assert_eq!(fixed.get_data_par(&old_name).await.unwrap(), vec![from_expr(Expr::GInt(11))]);
    assert_eq!(fixed.get_continuation_par(&[old_name]).await.unwrap().len(), 1);

    old_replay.reset(initial).await.unwrap();
    for (term, point, cost) in &prefix {
        old_replay.rig(point.log.clone()).await;
        let result = old_replay.evaluate(term, &rand).await.unwrap();
        assert!(result.succeeded(), "{:?}", result.errors);
        assert_eq!(result.cost.value, *cost);
        old_replay.check_replay_data().await.unwrap();
        assert_eq!(old_replay.create_checkpoint().await.unwrap().root, point.root);
    }
    let replayed_boundary = old_replay.create_checkpoint().await.unwrap().root;
    assert_eq!(replayed_boundary, boundary);

    for (label, start) in [("legacy-replayed", replayed_boundary), ("checkpoint", boundary)] {
        let (_, new_replay) = pair(history.clone(), JoinCleanupMode::PreserveWaiting).await;
        new_replay.reset(start).await.unwrap();
        for (term, point, cost) in &suffix {
            new_replay.rig(point.log.clone()).await;
            let result = new_replay.evaluate(term, &rand).await.unwrap();
            assert!(result.succeeded(), "{:?}", result.errors);
            assert_eq!(result.cost.value, *cost);
            new_replay.check_replay_data().await.unwrap();
            assert_eq!(new_replay.create_checkpoint().await.unwrap().root, point.root);
        }
        println!("N765 DEV SWITCH PASS {label}: two fresh readers, retained data, legacy waiter unchanged");
    }
}
