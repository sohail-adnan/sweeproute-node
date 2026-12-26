#!/usr/bin/env python3
"""Machine-enforced Rust baseline ratchet. Stdlib only; fails closed.
Existing debt is frozen in quality-baseline.json: counts may only go down.
New files: <=800 lines, zero unsafe/unwrap/expect/panic/todo in production.
"""
import argparse, hashlib, json, pathlib, re, subprocess, sys

_ap=argparse.ArgumentParser()
_ap.add_argument("--base-ref", default="")
_ap.add_argument("--self-test", action="store_true")
_args=_ap.parse_args()

def _ratchet_errors(base, cur):
    """Baseline may only ratchet down vs base; raising any cap fails."""
    errs=[]
    for k,v in cur.get("production_counts",{}).items():
        if v>base.get("production_counts",{}).get(k,0):
            errs.append(f"baseline raised: production_counts.{k} {base.get('production_counts',{}).get(k,0)} -> {v} (owner approval required)")
    for k,v in cur.get("file_line_caps",{}).items():
        # absent in base = default 800 cap
        if v>base.get("file_line_caps",{}).get(k,800):
            errs.append(f"baseline raised: file_line_caps.{k} {base.get('file_line_caps',{}).get(k,800)} -> {v} (owner approval required)")
    if cur.get("duplicate_10line_windows",0)>base.get("duplicate_10line_windows",0):
        errs.append(f"baseline raised: duplicate_10line_windows {base.get('duplicate_10line_windows',0)} -> {cur.get('duplicate_10line_windows',0)} (owner approval required)")
    return errs

def _artefact_errors(tracked_paths):
    """Reject git-tracked build/env artefacts (__pycache__, *.pyc, target/, .env except .env.example)."""
    errs=[]
    for raw in tracked_paths:
        if not raw: continue
        p=pathlib.PurePosixPath(raw)
        if "__pycache__" in p.parts or p.name.endswith(".pyc") or "target" in p.parts or (p.name==".env" or (p.name.startswith(".env.") and p.name!=".env.example")):
            errs.append(f"tracked artefact forbidden: {raw}")
    return errs

if _args.self_test:
    _base={"production_counts":{"expect":11},"file_line_caps":{},"duplicate_10line_windows":2}
    assert _ratchet_errors(_base,{"production_counts":{"expect":12},"file_line_caps":{},"duplicate_10line_windows":2}), "raised count must fail"
    assert _ratchet_errors(_base,{"production_counts":{"expect":11},"file_line_caps":{"src/x.rs":900},"duplicate_10line_windows":2}), "raised cap must fail"
    assert _ratchet_errors(_base,{"production_counts":{"expect":11},"file_line_caps":{},"duplicate_10line_windows":3}), "raised dup must fail"
    assert not _ratchet_errors(_base,_base), "equal baseline must pass"
    assert not _ratchet_errors(_base,{"production_counts":{"expect":10},"file_line_caps":{},"duplicate_10line_windows":1}), "lowered baseline must pass"
    assert len(_artefact_errors(["scripts/__pycache__/x.pyc","target/debug/app",".env",".env.local","foo.pyc"]))==5, "tracked artefacts must fail"
    assert not _artefact_errors([".env.example","src/main.rs","scripts/quality_gate.py"]), "clean tree must pass"
    print("quality gate self-test OK"); sys.exit(0)
ROOT=pathlib.Path(__file__).resolve().parent.parent
BASE=json.loads((ROOT/"quality-baseline.json").read_text())
errors=[]
for req in ["rustfmt.toml","clippy.toml","rust-toolchain.toml","quality-baseline.json"]:
    if not (ROOT/req).is_file(): errors.append(f"missing {req}")
if (ROOT/"Cargo.toml").is_file():
    for req in ["Cargo.lock","deny.toml"]:
        if not (ROOT/req).is_file(): errors.append(f"missing {req} (lockfile/deny required)")
    cargo=(ROOT/"Cargo.toml").read_text()
    if "rust-version" not in cargo: errors.append("MSRV rust-version missing in Cargo.toml")
    if 'unsafe_code = "forbid"' not in cargo: errors.append("unsafe_code=forbid lint missing")
_ls=subprocess.run(["git","ls-files","-z"],cwd=ROOT,capture_output=True,text=True)
if _ls.returncode==0: errors+=_artefact_errors(_ls.stdout.split("\0"))
else: errors.append("git ls-files failed; cannot verify tracked artefacts")
files=sorted(
    p for p in ROOT.rglob("*.rs")
    if "target" not in p.parts
    and (p.relative_to(ROOT).parts[0] == "src"
         or (p.relative_to(ROOT).parts[0] == "crates" and "src" in p.relative_to(ROOT).parts))
)
patterns={"unwrap":r"\.unwrap\(\)","expect":r"\.expect\(","panic":r"\bpanic!\(","todo":r"\b(?:todo|unimplemented)!\(","unsafe":r"\bunsafe\s*(?:\{|fn\b|impl\b|trait\b)"}
tot={k:0 for k in patterns}; dup_windows={}
for p in files:
    rel=str(p.relative_to(ROOT)); text=p.read_text(errors="replace"); lines=text.splitlines()
    cap=BASE.get("file_line_caps",{}).get(rel,800)
    if len(lines)>cap: errors.append(f"{rel}: {len(lines)} lines > cap {cap} (split module; cap only ratchets down)")
    prod="" if p.name == "tests.rs" else text.split("#[cfg(test)]",1)[0]
    # strip line comments and string literals for token counts
    prod=re.sub(r'//.*','',prod); prod=re.sub(r'"(?:\\.|[^"\\])*"','""',prod)
    for k,pat in patterns.items(): tot[k]+=len(re.findall(pat,prod))
    norm=[re.sub(r'\s+','',l) for l in prod.splitlines()]
    norm=[l for l in norm if len(l)>12 and not l.startswith('//')]
    for i in range(max(0,len(norm)-9)):
        h=hashlib.sha256("\n".join(norm[i:i+10]).encode()).hexdigest()
        dup_windows[h]=dup_windows.get(h,0)+1
dup=sum(v-1 for v in dup_windows.values() if v>1)
for k,v in tot.items():
    cap=BASE.get("production_counts",{}).get(k,0)
    if v>cap: errors.append(f"production {k}: {v} > baseline {cap} (use Result/?, no new panic paths)")
    print(f"{k}: {v} (baseline cap {cap})")
cap=BASE.get("duplicate_10line_windows",0)
print(f"duplicate_10line_windows: {dup} (baseline cap {cap})")
if dup>cap: errors.append(f"duplicated 10-line windows {dup} > baseline {cap} (extract shared crate/module)")
if _args.base_ref and set(_args.base_ref)!={"0"}:
    _r=subprocess.run(["git","show",f"{_args.base_ref}:quality-baseline.json"],capture_output=True,text=True)
    if _r.returncode==0:
        errors+=_ratchet_errors(json.loads(_r.stdout),BASE)
    else:
        print(f"note: no quality-baseline.json at base {_args.base_ref[:12]} (first introduction); ratchet base-diff skipped")
if errors:
    print("RUST QUALITY GATE FAILED:"); [print(" -",e) for e in errors]; sys.exit(1)
print("RUST QUALITY GATE OK")
