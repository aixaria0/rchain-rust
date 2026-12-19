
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

use rchain_models::block_version::{Activation, VersionSchedule};
use rchain_rholang::system_processes::BlockData;

const N765_TEST_HEIGHT: i64 = 10;
const N765_TEST_SCHEDULE: VersionSchedule = VersionSchedule::new(&[
    Activation { version: 1, from_height: 0 },
    Activation { version: 2, from_height: N765_TEST_HEIGHT },
]);

// Harness-only selection. The production compiled schedule is never altered.
fn n765_fixture_block(height: i64, claimed: i32) -> Result<(BlockData, JoinCleanupMode), &'static str> {
    let mut block = BlockData::empty();
    block.block_number = height.try_into().map_err(|_| "invalid height")?;
    let version = N765_TEST_SCHEDULE.version_at(i64::from(block.block_number));
    if claimed != version {
        return Err("wrong version for fixture height");
    }
    let mode = if version >= 2 { JoinCleanupMode::PreserveWaiting } else { JoinCleanupMode::Legacy };
    Ok((block, mode))
}

#[tokio::test]
async fn n765_select_test_policy_by_height_for_play_and_replay() {
    use rchain_rspace::factory::create_history_repository;
    use rchain_shared::store_manager::InMemoryStoreManager;
    let h = N765_TEST_HEIGHT;
    for (height, good, bad, expected) in [
        (h - 1, 1, 2, JoinCleanupMode::Legacy),
        (h, 2, 1, JoinCleanupMode::PreserveWaiting),
        (h + 1, 2, 1, JoinCleanupMode::PreserveWaiting),
    ] {
        assert_eq!(n765_fixture_block(height, good).unwrap().1, expected);
        assert!(n765_fixture_block(height, bad).is_err());
    }
    let manager = InMemoryStoreManager::default();
    let history: RhoHistoryRepository = create_history_repository(&manager, "rspace").await.unwrap();
    let rng = fixed_rand();
    let cases = [
        (h-3, 1, r#"for (@x <<- @"app-stream") { @"alpha"!(x) } | for (@y <<- @"app-stream") { @"beta"!(y) }"#),
        (h-2, 1, r#"@"app-stream"!(42)"#),
        (h-1, 1, r#"for (@x <<- @"new-stream") { @"new-alpha"!(x) } | for (@y <<- @"new-stream") { @"new-beta"!(y) }"#),
        (h, 2, r#"@"new-stream"!(17)"#),
        (h+1, 2, r#"for (@x <<- @"new-stream") { @"later-reader"!(x) }"#),
    ];
    let baseline: Vec<i64> = std::env::var("N765_OLD_COSTS").unwrap()
        .split_whitespace().map(|x| x.parse().unwrap()).collect();
    assert_eq!(baseline.len(),2);
    let initial = empty_root_hash_value();
    let mut root = initial;
    let mut records = Vec::new();
    for (i,(height,version,term)) in cases.iter().copied().enumerate() {
        let (block, mode) = n765_fixture_block(height, version).expect("fixture header");
        let (play, _) = n765_boundary_pair(history.clone(), mode).await;
        play.reset(root).await.unwrap();
        play.set_block_data(block);
        let result = play.evaluate(term, &rng).await.unwrap();
        assert!(result.succeeded(), "{:?}", result.errors);
        if i < 2 { assert_eq!(result.cost.value, baseline[i]); }
        if height == h {
            for ch in ["new-alpha","new-beta","new-stream"] {
                assert_eq!(play.get_data_par(&chan(ch)).await.unwrap(),vec![from_expr(Expr::GInt(17))],"{ch}");
            }
            assert!(play.get_continuation_par(&[chan("new-stream")]).await.unwrap().is_empty());
        }
        if height == h+1 {
            assert_eq!(play.get_data_par(&chan("later-reader")).await.unwrap(),vec![from_expr(Expr::GInt(17))]);
            assert_eq!(play.get_data_par(&chan("new-stream")).await.unwrap(),vec![from_expr(Expr::GInt(17))]);
        }
        let cp = play.create_checkpoint().await.unwrap();
        root = cp.root;
        if i == 1 { assert_eq!(root.to_hex(),"a68a26183405e49693bfb2d34a87bb4f203514d83175214bfc40a6f7701eb6c5"); }
        records.push((cp,result.cost.value));
    }
    let final_root = root;
    for (start,seed) in [(0,initial),(3,records[2].0.root)] {
        let mut replay_root = seed;
        for i in start..cases.len() {
            let (height,version,term) = cases[i];
            let (block,mode) = n765_fixture_block(height,version).expect("fixture header");
            let (_,replay) = n765_boundary_pair(history.clone(),mode).await;
            replay.reset(replay_root).await.unwrap();
            replay.set_block_data(block);
            replay_root = n765_replay_step(&replay,term,&rng,&records[i].0,records[i].1).await;
        }
        assert_eq!(replay_root,final_root);
        println!("N765 height replay start={} final={}", start, replay_root.to_hex());
    }
    println!("N765 HEIGHT PASS: before, at and after; wrong fixture versions refused");
}
