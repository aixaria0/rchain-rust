"""CI only. Change the release table and rule binding in the disposable checkout."""
from pathlib import Path
import sys
height=int(sys.argv[1])
assert height in (10,24)
models=Path("models/src/block_version.rs")
src=models.read_text()
old="""pub const SCHEDULE: &[Activation] = &[Activation {
    version: 1,
    from_height: 0,
}];"""
new=f"""pub const SCHEDULE: &[Activation] = &[
    Activation {{ version: 1, from_height: 0 }},
    Activation {{ version: 2, from_height: {height} }},
];"""
assert src.count(old)==1
src=src.replace(old,new)
for a,b in [("pub const CURRENT: i32 = 1;","pub const CURRENT: i32 = 2;"),
            ("pub const SUPPORTED: [i32; 1] = [CURRENT];","pub const SUPPORTED: [i32; 2] = [1, CURRENT];")]:
    assert src.count(a)==1
    src=src.replace(a,b)
models.write_text(src)
casper=Path("casper/src/runtime_manager.rs")
src=casper.read_text()
binding="const JOIN_CLEANUP_INTRODUCED_IN: Option<i32> = None;"
assert src.count(binding)==1
casper.write_text(src.replace(binding,binding.replace("None","Some(2)")))
