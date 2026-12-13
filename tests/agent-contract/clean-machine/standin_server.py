#!/usr/bin/env python3
"""Die Anbieter der Agenten als Stellvertreter für den Lauf auf der frischen
Maschine (GitHub #201).

Ein HTTPS-Server auf einer Adresse des Dokumentationsnetzes, mit einem Blatt
der Test-CA für jeden Host, den die Stellvertreter in
`tests/agent-contract/stand-ins/` als Quelle ihrer Installation nennen
(`# contract: vendor-source`):

- eine Adresse `https://host/pfad` liefert ein Installationsskript, das das
  Programm des Stellvertreters dort ablegt, wo das echte Rezept es erwartet
  (`# contract: vendor-program`);
- `npm:<paket>` liefert auf `registry.npmjs.org` ein Paketdokument und ein
  Archiv, das `npm install --global` in denselben Baum legt wie das echte
  Paket, mit dem Stellvertreter als Programm und der Version 9.0.1.

Alles andere ist `404`. Jede Anfrage steht mit Host, Pfad und Status im
Protokoll. Kein echter Anbieter wird erreicht, kein echtes Programm geladen.

Aufrufe:
  standin_server.py --hosts STAND_INS          die Hosts, eine Zeile je Host
  standin_server.py --serve STAND_INS --addr A --cert C --key K --log L
                                               dient bis zum Ende; schreibt
                                               `READY` auf stdout, sobald er
                                               lauscht
"""

import argparse
import base64
import hashlib
import io
import json
import os
import ssl
import sys
import tarfile
import urllib.parse
from http.server import BaseHTTPRequestHandler, ThreadingHTTPServer

VERSION = "9.0.1"
REGISTRY = "registry.npmjs.org"
END = "CONTRACT_STAND_IN_201"


def stand_ins(directory):
    """Jeder Stellvertreter: seine Zeilen `# contract:` und sein Text."""
    found = []
    for name in sorted(os.listdir(directory)):
        if not name.endswith(".sh"):
            continue
        with open(os.path.join(directory, name), encoding="utf-8") as handle:
            text = handle.read()
        facts = {}
        for line in text.splitlines():
            if line.startswith("# contract: "):
                key, _, value = line[len("# contract: "):].partition(" ")
                facts.setdefault(key, []).append(value.strip())
        found.append((facts, text))
    return found


def installer(program_path, text):
    """Das Installationsskript: der Stellvertreter unter `$HOME/<pfad>`."""
    if "\n" + END + "\n" in text:
        raise SystemExit("a stand-in contains the end marker of its here-document")
    return (
        "set -eu\n"
        f'program="$HOME/{program_path}"\n'
        'mkdir -p "$(dirname "$program")"\n'
        f"cat > \"$program\" <<'{END}'\n{text}{END}\n"
        'chmod 0755 "$program"\n'
    ).encode()


def npm_package(package, program, text):
    """Paketdokument und Archiv eines npm-Pakets mit dem Stellvertreter."""
    base = package.split("/")[-1]
    manifest = {"name": package, "version": VERSION, "bin": {program: f"bin/{program}"}}
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as archive:
        for name, body, mode in (
            ("package/package.json", json.dumps(manifest).encode(), 0o644),
            (f"package/bin/{program}", text.encode(), 0o755),
        ):
            info = tarfile.TarInfo(name)
            info.size = len(body)
            info.mode = mode
            info.mtime = 0
            archive.addfile(info, io.BytesIO(body))
    tgz = buffer.getvalue()
    tarball_path = f"/{package}/-/{base}-{VERSION}.tgz"
    version = dict(
        manifest,
        dist={
            "tarball": f"https://{REGISTRY}{tarball_path}",
            "integrity": "sha512-" + base64.b64encode(hashlib.sha512(tgz).digest()).decode(),
            "shasum": hashlib.sha1(tgz).hexdigest(),
        },
    )
    document = {"name": package, "dist-tags": {"latest": VERSION}, "versions": {VERSION: version}}
    return {f"/{package}": json.dumps(document).encode(), tarball_path: tgz}


def routes(directory):
    """`(host, pfad) -> inhalt` für alle Stellvertreter."""
    served = {}
    for facts, text in stand_ins(directory):
        agent = (facts.get("agent") or ["?"])[0]
        source = (facts.get("vendor-source") or [""])[0]
        program = (facts.get("vendor-program") or [""])[0]
        if not source or not program:
            raise SystemExit(f"{agent}: no vendor-source or vendor-program")
        if source.startswith("npm:"):
            name = program.rsplit("/", 1)[-1]
            for path, body in npm_package(source[len("npm:"):], name, text).items():
                served[(REGISTRY, path)] = body
        else:
            url = urllib.parse.urlsplit(source)
            served[(url.hostname, url.path or "/")] = installer(program, text)
    return served


class Handler(BaseHTTPRequestHandler):
    """Liefert, was `routes` kennt; schreibt jede Anfrage ins Protokoll."""

    protocol_version = "HTTP/1.1"
    server_version = "humanitl-contract-standin/201"
    sys_version = ""

    def do_GET(self):  # noqa: N802 (Name kommt aus BaseHTTPRequestHandler)
        """Beantwortet eine GET-Anfrage."""
        host = (self.headers.get("Host") or "").split(":")[0].lower()
        path = urllib.parse.unquote(urllib.parse.urlsplit(self.path).path)
        body = self.server.routes.get((host, path))
        status = 200 if body is not None else 404
        if body is None:
            body = b"not served by the contract stand-in\n"
        with open(self.server.log_path, "a", encoding="utf-8") as log:
            log.write(f"{host} {path} {status}\n")
        self.send_response(status)
        self.send_header("Content-Length", str(len(body)))
        kind = "application/json" if path.startswith("/@") and not path.endswith(".tgz") else "application/octet-stream"
        self.send_header("Content-Type", kind)
        self.end_headers()
        self.wfile.write(body)

    def log_message(self, *_args):
        """Das eigene Protokoll reicht."""


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--hosts", metavar="STAND_INS")
    parser.add_argument("--serve", metavar="STAND_INS")
    parser.add_argument("--addr")
    parser.add_argument("--cert")
    parser.add_argument("--key")
    parser.add_argument("--log")
    args = parser.parse_args()
    if args.hosts:
        for host in sorted({host for host, _ in routes(args.hosts)}):
            print(host)
        return 0
    if not (args.serve and args.addr and args.cert and args.key and args.log):
        parser.error("--serve needs --addr, --cert, --key and --log")
    server = ThreadingHTTPServer((args.addr, 443), Handler)
    server.routes = routes(args.serve)
    server.log_path = args.log
    context = ssl.SSLContext(ssl.PROTOCOL_TLS_SERVER)
    context.load_cert_chain(args.cert, args.key)
    server.socket = context.wrap_socket(server.socket, server_side=True)
    print("READY", flush=True)
    server.serve_forever()
    return 0


if __name__ == "__main__":
    sys.exit(main())
