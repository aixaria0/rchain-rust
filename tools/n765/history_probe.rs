
// Test-only cross-revision probe: everyday single-use consumers of an application stream.
fn n765_produce(p: &rchain_rspace::trace::event::Produce) -> String {
    format!("rchain_rspace::trace::event::Produce::from_hash(n765_hash({:?}),n765_hash({:?}),{})",
        p.channels_hash.to_hex(), p.hash.to_hex(), p.persistent)
}
fn n765_consume(c: &rchain_rspace::trace::event::Consume) -> String {
    let channels = c.channels_hashes.iter().map(|h| format!("n765_hash({:?})", h.to_hex())).collect::<Vec<_>>().join(",");
    format!("rchain_rspace::trace::event::Consume::from_hash(vec![{}],n765_hash({:?}),{})",
        channels, c.hash.to_hex(), c.persistent)
}
fn n765_event(e: &Event) -> String {
    match e {
        Event::Produce(p) => format!("Event::Produce({})", n765_produce(p)),
        Event::Consume(c) => format!("Event::Consume({})", n765_consume(c)),
        Event::Comm(c) => {
            let ps = c.produces.iter().map(n765_produce).collect::<Vec<_>>().join(",");
            let ps_seen = c.times_repeated.iter().map(|(p, n)| format!("({},{}usize)", n765_produce(p), n)).collect::<Vec<_>>().join(",");
            format!("Event::Comm(rchain_rspace::trace::event::Comm{{consume:{},produces:vec![{}],peeks:vec!{:?}.into_iter().collect(),times_repeated:vec![{}].into_iter().collect()}})",
                n765_consume(&c.consume), ps, c.peeks.iter().copied().collect::<Vec<_>>(), ps_seen)
        }
    }
}
#[allow(dead_code)]
fn n765_hash(s: &str) -> Blake2b256Hash {
    Blake2b256Hash::from_hex_either(s).expect("fixture hash")
}
#[tokio::test]
async fn n765_compare_legacy_trace_and_root() {
    let (rt, rr) = build_runtime_pair().await;
    let rng = fixed_rand();
    let fixture_path = std::env::var("N765_FIXTURE").unwrap();
    let prep = r#"for (@x <<- @"app-stream") { @"alpha"!(x) } | for (@y <<- @"app-stream") { @"beta"!(y) }"#;
    let publish = r#"@"app-stream"!(42)"#;
    let res = rt.evaluate(prep, &rng).await.unwrap();
    assert!(res.succeeded(), "{:?}", res.errors);
    assert_eq!(rt.get_continuation_par(&[chan("app-stream")]).await.unwrap().len(), 2);
    let pre = rt.create_checkpoint().await.unwrap();
    if std::env::var("N765_MODE").unwrap() == "legacy" {
        let res = rt.evaluate(publish, &rng).await.unwrap();
        assert!(res.succeeded(), "{:?}", res.errors);
        let alpha = rt.get_data_par(&chan("alpha")).await.unwrap().len();
        let beta = rt.get_data_par(&chan("beta")).await.unwrap().len();
        let datum = rt.get_data_par(&chan("app-stream")).await.unwrap().len();
        let pending = rt.get_continuation_par(&[chan("app-stream")]).await.unwrap().len();
        assert_eq!((alpha + beta, datum, pending), (1, 1, 1));
        println!("N765 captured legacy peeks: results={} data={} pending={}", alpha+beta, datum, pending);
        let post = rt.create_checkpoint().await.unwrap();
        rr.reset(pre.root).await.unwrap();
        rr.rig(post.log.clone()).await;
        assert!(rr.evaluate(publish, &rng).await.unwrap().succeeded());
        rr.check_replay_data().await.unwrap();
        assert_eq!(rr.create_checkpoint().await.unwrap().root, post.root);
        let events = post.log.iter().map(n765_event).collect::<Vec<_>>().join(",\n");
        let fixture = format!("({:?}, {:?}, vec![{}])", pre.root.to_hex(), post.root.to_hex(), events);
        std::fs::write(fixture_path, fixture).unwrap();
        println!("N765 legacy self replay matches pre={} post={}", pre.root.to_hex(), post.root.to_hex());
    } else {
        let (expected_pre, expected_post, trace): (&str, &str, Vec<Event>) =
            include!(env!("N765_FIXTURE"));
        assert!(!trace.is_empty());
        assert_eq!(pre.root.to_hex(), expected_pre, "fixtures had different pre-state");
        rr.reset(pre.root).await.unwrap();
        rr.rig(trace).await;
        match rr.evaluate(publish, &rng).await {
            Ok(res) if res.succeeded() => {}
            _ => { println!("N765 compatibility=execution_refusal"); return; }
        }
        if let Err(e) = rr.check_replay_data().await {
            println!("N765 compatibility=trace_refusal observed={:?}", e);
            return;
        }
        let candidate_post = rr.create_checkpoint().await.unwrap().root.to_hex();
        let verdict = if candidate_post == expected_post { "root_matches" } else { "root_differs" };
        println!("N765 compatibility={} legacy={} candidate={}", verdict, expected_post, candidate_post);
    }
}
