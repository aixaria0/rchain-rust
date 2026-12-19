// Diagnostic binary. run.py appends the exact runtime() constructor from rhocheck.
use rchain_crypto::hash::blake2b512_random::Blake2b512Random;
use rchain_models::ast::{Expr, GUnforgeable, Par};
use rchain_models::par_ops::from_expr;
use rchain_models::sorted::SortedProc;
use rchain_rholang::pretty_printer::PrettyPrinter;
use rchain_rholang::runtime::RhoRuntime;

fn channel(s: &str) -> SortedProc {
    SortedProc::new(from_expr(Expr::GString(s.to_owned())))
}

fn private(p: &Par) -> bool {
    matches!(&p.unforgeables[..], [GUnforgeable::GPrivate(_)])
}

async fn inspect(rt: &RhoRuntime, step: usize) {
    // In these fixtures the only private channel with data or a linear waiter
    // is ex1. Installed system handlers and the stdout forwarder are persistent.
    let hot = rt.get_hot_changes().await;
    let keys: Vec<_> = hot.iter().filter(|(k, row)| {
        k.len() == 1 && private(k[0].as_par())
            && (!row.data.is_empty() || row.wks.iter().any(|c| !c.persist))
    }).map(|(k, _)| k[0].clone()).collect();
    assert_eq!(keys.len(), 1, "ambiguous source in hot store: {keys:?}");
    let key = &keys[0];
    let data = rt.get_data_par(key).await.unwrap();
    let wks = rt.get_continuation(std::slice::from_ref(key)).await.unwrap();
    let peeks = wks.iter().filter(|w| !w.peeks.is_empty()).count();
    let joins = rt.get_joins(key).await.unwrap();
    let indexed = joins.iter().filter(|v| v.as_slice() == std::slice::from_ref(key)).count();
    let a = rt.get_data_par(&channel("result:A")).await.unwrap();
    let b = rt.get_data_par(&channel("result:B")).await.unwrap();
    let tap = rt.get_data_par(&channel("tap:stdout")).await.unwrap();
    let fmt = PrettyPrinter::new();
    let render = |v: &[Par]| v.iter().map(|p| fmt.build_string(p)).collect::<Vec<_>>().join(",");
    let same = data.len()==1 && (!a.is_empty() || !b.is_empty()) &&
        a.iter().chain(&b).all(|p| p == &data[0]);
    println!("STATE step={step} a={} b={} data={} waiting={} peeks={peeks} indexed={indexed} equal={same} private={} tap={} key={} value={} A={} B={} tap_values={}",
        a.len(), b.len(), data.len(), wks.len(), data.len()==1 && private(&data[0]), tap.len(),
        fmt.build_string(key.as_par()), render(&data), render(&a), render(&b), render(&tap));
    for (_, body) in rt.get_continuation_par(std::slice::from_ref(key)).await.unwrap() {
        println!("WAITING {:?}", fmt.build_string(&body));
    }
}

async fn run() {
    let rt = runtime().await;
    let seed: u8 = std::env::args().nth(1).unwrap().parse().unwrap();
    for (i, path) in std::env::args().skip(2).enumerate() {
        let term = std::fs::read_to_string(path).unwrap();
        let rand = Blake2b512Random::from_init(&[seed.wrapping_add(i as u8); 32]);
        let result = rt.evaluate(&term, &rand).await.unwrap();
        assert!(result.errors.is_empty(), "{:?}", result.errors);
        inspect(&rt, i).await;
    }
}

fn main() {
    std::thread::Builder::new().stack_size(64 << 20).spawn(|| {
        tokio::runtime::Builder::new_multi_thread().thread_stack_size(64 << 20)
            .enable_all().build().unwrap().block_on(run())
    }).unwrap().join().unwrap();
}
