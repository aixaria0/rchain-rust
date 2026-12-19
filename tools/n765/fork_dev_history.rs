#[tokio::test]
async fn n765_dev_history_replays_legacy_receipts_and_roots() {
    let (rt, replay) = build_runtime_pair().await;
    let rand = fixed_rand();
    let cases = [
        r#"for (@x <<- @"n765-history-peek") { @"n765-history-peek-a"!(x) } | for (@y <<- @"n765-history-peek") { @"n765-history-peek-b"!(y) }"#,
        r#"@"n765-history-peek"!(17)"#,
        r#"for (@x <- @"n765-history-linear") { @"n765-history-linear-a"!(x) } | for (@y <- @"n765-history-linear") { @"n765-history-linear-b"!(y) }"#,
        r#"@"n765-history-linear"!(19)"#,
        r#"@"n765-history-linear"!(23)"#,
        r#"for (@x <<- @"n765-history-peek") { @"n765-history-later"!(x) }"#,
    ];
    let initial = rt.create_checkpoint().await.unwrap().root;
    let mut checkpoints = Vec::new();
    for (i, term) in cases.iter().enumerate() {
        let result = rt.evaluate(term, &rand).await.unwrap();
        assert!(result.succeeded(), "legacy step {i}: {:?}", result.errors);
        let point = rt.create_checkpoint().await.unwrap();
        println!("N765 DEV HISTORY STEP {i} {} {}", point.root.to_hex(), result.cost.value);
        checkpoints.push((point, result.cost.value));
    }

    // Replay from the beginning and again from the persisted root before the last two steps.
    for start in [0, 4] {
        let pre = if start == 0 { initial } else { checkpoints[start - 1].0.root };
        replay.reset(pre).await.unwrap();
        for (i, (point, cost)) in checkpoints.iter().enumerate().skip(start) {
            replay.rig(point.log.clone()).await;
            let result = replay.evaluate(cases[i], &rand).await.unwrap();
            assert!(result.succeeded(), "legacy replay step {i}: {:?}", result.errors);
            assert_eq!(result.cost.value, *cost);
            replay.check_replay_data().await.unwrap();
            assert_eq!(replay.create_checkpoint().await.unwrap().root, point.root);
        }
        println!("N765 DEV HISTORY REPLAY PASS {start}");
    }
}
