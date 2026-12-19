"""Build the rolling-upgrade fixture from the already-qualified loopback fixture."""
from pathlib import Path
src=Path("tools/n765/activation_loopback.rs").read_text()
def replace(old,new):
    global src
    assert src.count(old)==1, (old,src.count(old))
    src=src.replace(old,new)
replace("fn n765_spawn_loopback(\n    dir: &Path,", "fn n765_spawn_loopback(\n    binary: &Path,\n    dir: &Path,")
replace('let mut command = Command::new(env!("CARGO_BIN_EXE_rnode"));', 'let mut command = Command::new(binary);')
replace('    ChildGuard(Some(command.spawn().expect("spawn isolated rnode")))', '''    let child = command.spawn().expect("spawn isolated rnode");
    let guard = ChildGuard(Some(child));
    n765_assert_executable(&guard, binary);
    guard''')
replace("async fn n765_wait_http(",'''fn n765_assert_executable(node: &ChildGuard, binary: &Path) {
    let pid = node.0.as_ref().unwrap().id();
    let actual = std::fs::read_link(format!("/proc/{pid}/exe")).unwrap();
    assert_eq!(actual, binary.canonicalize().unwrap(), "actual executable for PID {pid}");
}

async fn n765_stop_for_upgrade(mut node: ChildGuard, log: &Path) {
    let child = node.0.as_mut().unwrap();
    let pid = child.id();
    let status = Command::new("kill").args(["-TERM", &pid.to_string()]).status().unwrap();
    assert!(status.success(), "signal the receiver's owned fixture PID");
    let deadline = tokio::time::Instant::now() + Duration::from_secs(30);
    loop {
        if let Some(status) = child.try_wait().unwrap() {
            assert!(status.success(), "receiver did not shut down cleanly: {status} {}", node_log_tail(log));
            assert!(!Path::new(&format!("/proc/{pid}/exe")).exists(), "old receiver still running");
            let _ = node.0.take();
            return;
        }
        assert!(tokio::time::Instant::now() < deadline, "receiver shutdown timeout: {}", node_log_tail(log));
        tokio::time::sleep(Duration::from_millis(150)).await;
    }
}

async fn n765_wait_http(''')
replace("fn n765_loopback_peer_restarts_before_synthetic_boundary()", "fn n765_rolling_upgrade_switches_binaries_at_persisted_boundary()")
replace('        let ad = common::temp_dir("n765-producer");','''        let new_binary = Path::new(env!("CARGO_BIN_EXE_rnode")).canonicalize().unwrap();
        let old_binary = PathBuf::from(std::env::var_os("N765_OLD_RNODE").expect("old binary"))
            .canonicalize().unwrap();
        assert_ne!(old_binary, new_binary);
        let ad = common::temp_dir("n765-producer");''')
replace('        let bd = common::temp_dir("n765-receiver");','''        let bd = common::temp_dir("n765-receiver").canonicalize().unwrap();
        let sentinel = bd.join("n765-rolling-identity");
        std::fs::write(&sentinel, b"preserve the existing receiver directory").unwrap();''')
replace("n765_spawn_loopback(&ad, &alog", "n765_spawn_loopback(&new_binary, &ad, &alog")
replace("n765_spawn_loopback(&bd, &blog", "n765_spawn_loopback(&old_binary, &bd, &blog")
replace("n765_spawn_loopback(&bd, &rlog", "n765_spawn_loopback(&new_binary, &bd, &rlog")
replace("                drop(observer.take());",'''                n765_assert_executable(observer.as_ref().unwrap(), &old_binary);
                wait_anchor(&client, &b, 1).await;
                n765_stop_for_upgrade(observer.take().unwrap(), &blog).await;
                assert_eq!(sentinel.canonicalize().unwrap().parent().unwrap(), bd.as_path());
                assert_eq!(std::fs::read(&sentinel).unwrap().as_slice(), b"preserve the existing receiver directory");
                println!("N765 ROLLING OLD EXIT height=23 block={block_hash} root={root}");''')
replace('                println!("N765 LOOPBACK RESTART same directory, new process, same height 23 root");',
    '''                n765_assert_executable(&restarted, &new_binary);
                println!("N765 ROLLING NEW REOPEN height=23 block={block_hash} root={root}");''')
replace('                if h >= 22 { println!("N765 LOOPBACK PASS height={h} observations={n}"); }',
    '''                if h >= 22 {
                    n765_assert_executable(observer.as_ref().unwrap(), if h < 24 { &old_binary } else { &new_binary });
                    println!("N765 ROLLING PASS height={h} observations={n}");
                }''')
Path("tools/n765/activation_rolling_fixture.rs").write_text(src)
