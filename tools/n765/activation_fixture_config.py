from pathlib import Path
p = Path("casper/tests/common/mod.rs")
s = p.read_text()
old = """pub async fn build_runtime_manager_with_mode(mode: EffectMode) -> RuntimeManager {
    let manager ="""
new = """pub async fn build_runtime_manager_with_mode(mode: EffectMode) -> RuntimeManager {
    n765_build_runtime_manager(mode, true).await
}

pub async fn n765_build_runtime_manager(mode: EffectMode, use_fixture_domain: bool) -> RuntimeManager {
    let manager ="""
assert s.count(old) == 1
s = s.replace(old,new)
old = """    runtime
        .set_chain_domain(ChainDomain::from_genesis_hash(
            &rchain_models::block_hash::BlockHash::new([7u8; 32]),
        ))
        .expect("record the fixture chain domain");"""
assert s.count(old) == 1
s = s.replace(old, "    if use_fixture_domain {\n" + old + "\n    }")
p.write_text(s)
