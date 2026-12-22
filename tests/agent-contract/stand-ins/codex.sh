#!/bin/sh
# Der Stellvertreter für Codex im Vertragstest jedes Agenten (GitHub #201).
# Er hat die Form des echten Programms dort, wo Humanitl es anfasst:
# `--version`, die Geräteanmeldung `login --device-auth` mit Adresse und
# Einmalcode, die ohne Eingabe endet und `auth.json` in der Form von Codex
# unter `CODEX_HOME` schreibt, das Briefing in
# `/etc/codex/requirements.toml` und der eigene Schlüssel in
# `OPENAI_API_KEY`.
#
# Die Zeilen `# contract:` sind Daten: Der Test hält sie gegen das Register
# der Adapter (`daemon/crates/ipc/tests/agent_contract.rs`), dort steht auch,
# was jede Zeile `contract:` einer Sitzung bedeutet. `{marker}` in
# `login-input` ersetzt der Test durch einen Wert dieses Laufs.
#
# contract: agent codex
# contract: covers isolated-install login:device-code credential-file own-key config-dir
# contract: vendor-source npm:@openai/codex
# contract: vendor-program .npm-global/bin/codex
# contract: vendor-version-file .npm-global/lib/node_modules/@openai/codex/package.json
# contract: login-args login --device-auth
# contract: config-env CODEX_HOME
case "${1:-}" in
--version)
    echo "codex-cli 9.0.1 (contract stand-in)"
    exit 0
    ;;
login)
    if [ "${2:-}" = --device-auth ]; then
        echo "Open https://auth.openai.com/codex/device in your browser"
        echo "and enter the one-time code CNTR-4711"
        # A refresh token of this run, so the stored file differs per run.
        refresh="contract-refresh-$(od -An -N8 -tx1 /dev/urandom | tr -d ' \n')"
        printf '%s' '{"auth_mode":"chatgpt","OPENAI_API_KEY":null,"tokens":{"id_token":"contract.id.token","access_token":"contract.access.token","refresh_token":"'"$refresh"'","account_id":"contract-account"},"last_refresh":"2026-12-13T00:00:00Z"}' \
            > "$CODEX_HOME/auth.json"
        chmod 0600 "$CODEX_HOME/auth.json"
        echo "Successfully logged in"
        exit 0
    fi
    ;;
esac
# Die Vorgaben von Humanitl liest Codex aus `config.toml` unter `CODEX_HOME`,
# und nur dort; ohne sie fragte es nach einer Anmeldung statt den eingestellten
# Modellserver zu nehmen (GitHub #303). Ohne `ready` fällt der Gang.
if ! grep -q '^cli_auth_credentials_store = "file"$' "${CODEX_HOME:-/nonexistent}/config.toml"; then
    echo "contract: no config.toml of Humanitl under CODEX_HOME"
    exit 1
fi
# Mit dem Hintergrunddienst endete die Terminalansicht beim ersten Prompt: Sein
# Unix-Socket ist in der Sandbox verboten.
if ! grep -q '^daemon_auto_start = false$' "$CODEX_HOME/config.toml"; then
    echo "contract: the background server of Codex is not switched off"
    exit 1
fi
# Was die Sitzung an der Stelle des echten Agenten gelesen hat, als `cksum`
# (CRC und Länge), nie der Wert selbst; `none`, wenn dort nichts ist. Die
# Werte sind je Lauf zufällig, der Test rechnet nach; ein Stellvertreter, der
# nur behauptet, fällt durch.
sum_of() { if [ -n "$1" ]; then printf '%s' "$1" | cksum | awk '{print $1 "-" $2}'; else echo none; fi; }
file_sum() { if [ -f "$1" ]; then cksum < "$1" | awk '{print $1 "-" $2}'; else echo none; fi; }
line_sum() { line=; [ -f "$1" ] && IFS= read -r line < "$1"; sum_of "$line"; }
numbers() { if [ -f "$1" ]; then grep -o '[0-9]\{3,\}' "$1" | sort -un | tr '\n' ' ' | sed 's/ $//'; else echo none; fi; }
echo "contract: briefing $(numbers /etc/codex/requirements.toml)"
echo "contract: config-dir $(file_sum "${CODEX_HOME:-/nonexistent}/contract-201")"
echo "contract: credential-file $(file_sum "${CODEX_HOME:-/nonexistent}/auth.json")"
echo "contract: own-key $(sum_of "${OPENAI_API_KEY:-}")"
echo "contract: ready"
