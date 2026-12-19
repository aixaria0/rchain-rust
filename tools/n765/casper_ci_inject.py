from pathlib import Path

def change(file, old, new, count=1):
    p = Path(file)
    s = p.read_text()
    assert s.count(old) == count, (file, old, s.count(old))
    p.write_text(s.replace(old, new))

rm = "casper/src/runtime_manager.rs"
change(rm, "use rchain_rspace::rspace::RSpace;", """
use rchain_rspace::rspace::{JoinCleanupMode, RSpace};

// Synthetic schedule injected ONLY into the discarded CI checkout.
const N765_SCHEDULE: rchain_models::block_version::VersionSchedule =
    rchain_models::block_version::VersionSchedule::new(&[
        rchain_models::block_version::Activation { version: 1, from_height: 0 },
        rchain_models::block_version::Activation { version: 2, from_height: 10 },
    ]);

pub fn n765_version_at(height: i64) -> i32 {
    N765_SCHEDULE.version_at(height)
}

fn n765_mode(height: BlockHeight) -> JoinCleanupMode {
    if n765_version_at(i64::from(height)) == 1 {
        JoinCleanupMode::Legacy
    } else {
        JoinCleanupMode::PreserveWaiting
    }
}
""")
change(rm, "    /// Fork a fresh, isolated play runtime seeded", """    pub async fn n765_fork_block_replay(
        &self, root: Blake2b256Hash, height: BlockHeight,
    ) -> Result<ReplayRhoRuntime, String> {
        if n765_mode(height) == JoinCleanupMode::Legacy {
            return self.fork_replay_runtime(root).await;
        }
        let reader = self.history_repo.get_history_reader(root).await;
        let space = Arc::new(RSpace::new(
            self.history_repo.clone(),
            Arc::new(InMemHotStore::new(reader.base())),
            Arc::new(RhoMatch),
        ).with_join_cleanup_mode(n765_mode(height)));
        let replay = rchain_rspace::replay_rspace::ReplayRSpace::new(space);
        ReplayRhoRuntime::create(Arc::new(replay), self.history_repo.clone(), SortedProc::default())
            .await
            .map_err(|e| e.to_string())
    }

    /// Fork a fresh, isolated play runtime seeded""")
change(rm, """        let reader_started = Instant::now();""", """        self.n765_fork_play(root, mode, JoinCleanupMode::Legacy).await
    }

    async fn n765_fork_play(
        &self, root: Blake2b256Hash, mode: EffectMode, cleanup: JoinCleanupMode,
    ) -> Result<RhoRuntime, String> {
        let reader_started = Instant::now();""")
change(rm, """        let (play, _replay) = RSpace::create_with_replay_and_native_store(
            self.history_repo.clone(),
            hot,
            Arc::new(RhoMatch),
            native_store,
        );""", """        let play = Arc::new(RSpace::with_native_store(
            self.history_repo.clone(),
            hot,
            Arc::new(RhoMatch),
            native_store,
        ).with_join_cleanup_mode(cleanup));""")
change(rm, """        let mut fell_back = false;""", """        let upgraded = if n765_mode(block_data.block_number) == JoinCleanupMode::PreserveWaiting {
            // The experiment deliberately does not qualify batching or relaxed execution.
            if self.batch.enabled || self.effect_mode != EffectMode::Sequential {
                return Err("n765 CI fixture supports sequential execution only".to_string());
            }
            Some(self.n765_fork_play(*start_hash, EffectMode::Sequential,
                n765_mode(block_data.block_number)).await?)
        } else {
            None
        };
        let block_runtime = upgraded.as_ref().unwrap_or(&self.runtime);
        let mut fell_back = false;""")
change(rm, """                &self.runtime,
                start_hash,
                terms,
                system_deploys,""", """                block_runtime,
                start_hash,
                terms,
                system_deploys,""")
change("casper/src/validate.rs", "    block_version_for_schedule(b, COMPILED)", "    block_version_for_schedule(b, crate::runtime_manager::N765_SCHEDULE)")
change("casper/src/validate.rs", "VersionSchedule, COMPILED, SUPPORTED", "VersionSchedule, SUPPORTED")
change(rm, "const N765_SCHEDULE:", "pub(crate) const N765_SCHEDULE:")
change("casper/src/blocks/proposer/block_creator.rs",
       "use rchain_models::block_version::version_at;",
       "use crate::runtime_manager::n765_version_at as version_at;")
change("casper/src/interpreter_util.rs", ".fork_replay_runtime(pre_state.pre_state_hash)", ".n765_fork_block_replay(pre_state.pre_state_hash, block.block_number)", count=2)
change("casper/src/merging.rs", "runtime.fork_replay_runtime(pre_state_hash).await?", "runtime.n765_fork_block_replay(pre_state_hash, block.block_number).await?")
