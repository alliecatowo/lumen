"""Stage a Cloudflare Pages static site from a single untrusted build ZIP."""

from pathlib import Path
import re
import stat
import sys
from zipfile import ZipFile

# Reject executable Pages entry points, configuration and path aliases.
RESERVED = {"_worker.js", "functions", "_routes.json", "_headers", "_redirects",
            "wrangler.toml", "wrangler.json", "wrangler.jsonc", "node_modules"}


def unpack(incoming, target):
    archive, = incoming.iterdir()
    if archive.is_symlink() or not archive.is_file():
        raise ValueError("Expected one archive")
    target.mkdir(parents=True, exist_ok=False)
    with ZipFile(archive) as site:
        if len(site.infolist()) > 20_000 or sum(f.file_size for f in site.infolist()) > 512 * 1024**2:
            raise ValueError("Site exceeds staging limit")
        for item in site.infolist():
            parts = item.filename.split("/")
            if (item.orig_filename != item.filename or item.file_size > 25 * 1024**2
                    or stat.S_IFMT(item.external_attr >> 16) not in (0, stat.S_IFREG)
                    or any(not re.fullmatch(r"[a-zA-Z0-9_@.-]+", p) or p.lower() in RESERVED
                           or (p.startswith(".") and p not in {".well-known", ".gitignore"})
                           for p in parts)):
                raise ValueError("Invalid static asset")
            dest = target.joinpath(*parts)
            dest.parent.mkdir(parents=True, exist_ok=True)
            with dest.open("xb") as out:
                out.write(site.read(item))
    if not (target / "index.html").is_file():
        raise ValueError("Missing site index")


if __name__ == "__main__":
    unpack(Path(sys.argv[1]), Path(sys.argv[2]))
