
use rchain_rholang::storage::RhoHistoryRepository;
use rchain_rspace::checkpoint::Checkpoint;
use rchain_rspace::hot_store::InMemHotStore;
use rchain_rspace::replay_rspace::ReplayRSpace;
use rchain_rspace::rspace::{JoinCleanupMode, RSpace};

async fn n765_boundary_pair(history: RhoHistoryRepository, mode: JoinCleanupMode)
    -> (rchain_rholang::runtime::RhoRuntime, rchain_rholang::runtime::ReplayRhoRuntime) {
    use rchain_rholang::{runtime::{ReplayRhoRuntime, RhoRuntime}, storage::RhoMatch};
    let reader = history.get_history_reader(history.root()).await;
    let space = Arc::new(RSpace::new(history.clone(), Arc::new(InMemHotStore::new(reader.base())), Arc::new(RhoMatch)).with_join_cleanup_mode(mode));
    let replay = Arc::new(ReplayRSpace::new(space.clone()));
    let play = RhoRuntime::create(space, history.clone(), SortedProc::default()).await.unwrap();
    let replay = ReplayRhoRuntime::create(replay, history, SortedProc::default()).await.unwrap();
    (play, replay)
}
async fn n765_replay_step(rr: &rchain_rholang::runtime::ReplayRhoRuntime, source: &str,
    rng: &Blake2b512Random, cp: &Checkpoint, cost: i64) -> Blake2b256Hash {
    rr.rig(cp.log.clone()).await;
    let result = rr.evaluate(source, rng).await.unwrap();
    assert!(result.succeeded(), "{:?}", result.errors);
    assert_eq!(result.cost.value, cost, "replay changed cost");
    rr.check_replay_data().await.unwrap();
    let root = rr.create_checkpoint().await.unwrap().root;
    assert_eq!(root, cp.root, "replay changed checkpoint");
    root
}
#[tokio::test]
async fn n765_synthetic_boundary_preserves_old_prefix_and_corrects_new_suffix() {
    use rchain_rspace::factory::create_history_repository;
    use rchain_shared::store_manager::InMemoryStoreManager;
    let manager = InMemoryStoreManager::default();
    let history: RhoHistoryRepository = create_history_repository(&manager, "rspace").await.unwrap();
    let rng = fixed_rand();
    let old = [
        r#"for (@x <<- @"app-stream") { @"alpha"!(x) } | for (@y <<- @"app-stream") { @"beta"!(y) }"#,
        r#"@"app-stream"!(42)"#,
    ];
    let new = [
        r#"for (@x <<- @"new-stream") { @"new-alpha"!(x) } | for (@y <<- @"new-stream") { @"new-beta"!(y) }"#,
        r#"@"new-stream"!(17)"#,
    ];
    let baseline: Vec<i64> = std::env::var("N765_OLD_COSTS").unwrap()
        .split_whitespace().map(|x| x.parse().unwrap()).collect();
    assert_eq!(baseline.len(),2);
    let (play, _) = n765_boundary_pair(history.clone(), JoinCleanupMode::Legacy).await;
    let start = empty_root_hash_value();
    play.reset(start).await.unwrap();
    let mut prefix = Vec::new();
    for (i, term) in old.iter().enumerate() {
        let v = play.evaluate(term, &rng).await.unwrap();
        assert!(v.succeeded(), "{:?}", v.errors);
        assert_eq!(v.cost.value, baseline[i]);
        prefix.push(play.create_checkpoint().await.unwrap());
    }
    let boundary = prefix[1].root;
    assert_eq!(boundary.to_hex(), "a68a26183405e49693bfb2d34a87bb4f203514d83175214bfc40a6f7701eb6c5");
    let (fresh, _) = n765_boundary_pair(history.clone(), JoinCleanupMode::PreserveWaiting).await;
    fresh.reset(boundary).await.unwrap();
    let mut suffix = Vec::new();
    for term in new {
        let v = fresh.evaluate(term, &rng).await.unwrap();
        assert!(v.succeeded(), "{:?}", v.errors);
        suffix.push((fresh.create_checkpoint().await.unwrap(), v.cost.value));
    }
    for ch in ["new-alpha", "new-beta", "new-stream"] {
        assert_eq!(fresh.get_data_par(&chan(ch)).await.unwrap(), vec![from_expr(Expr::GInt(17))], "{ch}");
    }
    assert!(fresh.get_continuation_par(&[chan("new-stream")]).await.unwrap().is_empty());
    assert_eq!(fresh.get_continuation_par(&[chan("app-stream")]).await.unwrap().len(), 1);
    let (_, replay_old) = n765_boundary_pair(history.clone(), JoinCleanupMode::Legacy).await;
    replay_old.reset(start).await.unwrap();
    let mut replayed_boundary = start;
    for (i, term) in old.iter().enumerate() {
        replayed_boundary = n765_replay_step(&replay_old, term, &rng, &prefix[i], baseline[i]).await;
    }
    assert_eq!(replayed_boundary, boundary);
    for seed in [replayed_boundary, boundary] {
        let (_, replay_new) = n765_boundary_pair(history.clone(), JoinCleanupMode::PreserveWaiting).await;
        replay_new.reset(seed).await.unwrap();
        let mut final_root = seed;
        for (i, term) in new.iter().enumerate() {
            final_root = n765_replay_step(&replay_new, term, &rng, &suffix[i].0, suffix[i].1).await;
        }
        assert_eq!(final_root, suffix[1].0.root);
        println!("N765 boundary replay matched from {} to {}", seed.to_hex(), final_root.to_hex());
    }
    println!("N765 BOUNDARY PASS: legacy cost and root preserved; corrected suffix agrees across both replay starts");
}
