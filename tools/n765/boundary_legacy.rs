
#[tokio::test]
async fn n765_pin_legacy_boundary_costs() {
    let (rt, _) = build_runtime_pair().await;
    let rng = fixed_rand();
    let before = rt.evaluate(
        r#"for (@x <<- @"app-stream") { @"alpha"!(x) } | for (@y <<- @"app-stream") { @"beta"!(y) }"#,
        &rng,
    ).await.unwrap();
    assert!(before.succeeded(), "{:?}", before.errors);
    let registration = rt.create_checkpoint().await.unwrap();
    assert_eq!(registration.root.to_hex(), "ce6a0df2b005c37a4a796ec57f575d6758374fbd6dc6a152b56c4cdd7d6b6960");
    let after = rt.evaluate(r#"@"app-stream"!(42)"#, &rng).await.unwrap();
    assert!(after.succeeded(), "{:?}", after.errors);
    let boundary = rt.create_checkpoint().await.unwrap();
    assert_eq!(boundary.root.to_hex(), "a68a26183405e49693bfb2d34a87bb4f203514d83175214bfc40a6f7701eb6c5");
    println!("N765 LEGACY_COSTS {} {}", before.cost.value, after.cost.value);
}
