"""Rebuild the library-only source from the pinned crates.io archive and pVault patch."""
import hashlib
import subprocess
import sys
import tarfile
import tempfile
from pathlib import Path

root = Path(__file__).resolve().parent
archive = Path(sys.argv[1])
checksum = "75faa0e88a2a8d639114d3fbbd8b45bce5a12b7c715a830e7a5bc3b46bf3a4b7"
if hashlib.sha256(archive.read_bytes()).hexdigest() != checksum:
    raise SystemExit("Wrong keepassxcr 0.3.1 archive")
with tempfile.TemporaryDirectory() as work:
    with tarfile.open(archive) as source:
        for member in source:
            path = Path(member.name).relative_to("keepassxcr-0.3.1")
            if path.suffix != ".rs" or path.parts[0] != "src" or path.parts[1] in ("main.rs", "cli"):
                continue
            dest = Path(work) / path
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(source.extractfile(member).read())
    subprocess.run(["git", "apply", str(root / "pvault.patch")], cwd=work, check=True)
    for path in (Path(work) / "src").rglob("*.rs"):
        dest = root / path.relative_to(work)
        if "--check" in sys.argv:
            if path.read_bytes() != dest.read_bytes():
                raise SystemExit(f"Source differs from patch: {dest.name}")
        else:
            dest.parent.mkdir(parents=True, exist_ok=True)
            dest.write_bytes(path.read_bytes())
