#[tokio::test]
async fn n765_dev_baseline() {
    let (rt, replay) = build_runtime_pair().await;
    let rand = fixed_rand();
    let shared = chan("n765-old");
    let registered = rt.evaluate(
        r#"for (@x <<- @"n765-old") { @"n765-a"!(x) } | for (@y <<- @"n765-old") { @"n765-b"!(y) }"#,
        &rand,
    ).await.unwrap();
    assert!(registered.succeeded(), "{:?}", registered.errors);
    assert_eq!(rt.get_continuation_par(&[shared.clone()]).await.unwrap().len(), 2);
    let before = rt.create_checkpoint().await.unwrap();
    let source = r#"@"n765-old"!(42)"#;
    let result = rt.evaluate(source, &rand).await.unwrap();
    assert!(result.succeeded(), "{:?}", result.errors);
    let a = rt.get_data_par(&chan("n765-a")).await.unwrap();
    let b = rt.get_data_par(&chan("n765-b")).await.unwrap();
    let expected = from_expr(Expr::GInt(42));
    assert_eq!(a.len() + b.len(), 1);
    assert!(a.iter().chain(b.iter()).all(|x| x == &expected));
    assert_eq!(rt.get_data_par(&shared).await.unwrap(), vec![expected]);
    assert_eq!(rt.get_continuation_par(&[shared]).await.unwrap().len(), 1);
    let after = rt.create_checkpoint().await.unwrap();

    replay.reset(before.root).await.unwrap();
    replay.rig(after.log.clone()).await;
    let result = replay.evaluate(source, &rand).await.unwrap();
    assert!(result.succeeded(), "{:?}", result.errors);
    replay.check_replay_data().await.unwrap();
    assert_eq!(replay.create_checkpoint().await.unwrap().root, after.root);
    println!("N765 DEV COMMITMENT {} {}", before.root.to_hex(), after.root.to_hex());
    println!("N765 DEV BASELINE PASS: one receipt, one waiter, retained datum, same replay root");
}
