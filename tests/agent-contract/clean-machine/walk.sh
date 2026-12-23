#!/usr/bin/env bash
# Der Vertragstest jedes Agenten durch den echten Hintergrunddienst und die
# echte Kommandozeile (GitHub #201), als gewöhnlicher Nutzer.
#
# Aufruf: walk.sh [--bin DIR] [--profiles DIR]
#
#   --bin       wo `humanitld` und `humanitl` liegen; ohne den Schalter die
#               des installierten Pakets (/usr/lib/humanitl/bin)
#   --profiles  Sandbox-Profile, die der Lauf in seinen eigenen
#               Konfigurationsordner legt; nur für einen Lauf gegen einen
#               Bau aus dem Arbeitsbaum. Ohne den Schalter gelten die
#               Profile des Pakets.
#
# Was der Lauf tut, der Reihe nach:
#
# 1. Ein eigener Nutzer- und Netz-Namensraum (`e2e_netns`), darin auf `lo`
#    eine Adresse aus TEST-NET-2 (198.51.100.7, nicht privat, nirgends
#    geroutet; dieselbe Wahl wie `tests/e2e/lib.sh`). Nichts erreicht das
#    Netz draußen.
# 2. Eine Test-CA (`tests/e2e/fake-upstream/gen-test-ca.sh`) und der
#    Stellvertreter-Server (`standin_server.py`) für die Hosts, die die
#    Stellvertreter als Quelle ihrer Installation nennen. Der Daemon kennt
#    sie über `resolver.overrides` und traut der CA nur mit
#    `--allow-test-ca` und `resolver.test_ca`.
# 3. `humanitld` des Pakets im eigenen XDG-Baum, dann `humanitl doctor`
#    gegen ihn.
# 4. Für jeden Agenten, den `humanitl agents status` nennt (also das Register
#    des installierten Programms, keine Liste von Hand): ein Stellvertreter
#    muss da sein; Quelle `depot`, Installation über das Skript oder das
#    npm-Paket des Anbieters (`agents.<id>.install = "vendor-script"`),
#    Anmeldung in der erklärten Form am Pseudoterminal (`drive.py`), zwei
#    Sitzungen mit `humanitl run`, dazu eine mit eigenem Schlüssel und eine
#    mit eigenen Anbietern, wo der Stellvertreter sie abdeckt. Jede Sitzung
#    muss die Zeilen `contract: … yes` zeigen, die zu ihrer Abdeckung gehören,
#    wie im Rust-Test `daemon/crates/ipc/tests/agent_contract.rs`.
#
# Braucht `bwrap` (aus den Abhängigkeiten des Pakets), unprivilegierte
# Nutzer-Namensräume, `unshare`, `setpriv` und `ip`, `python3`, `openssl`, `curl`, und
# für die Agenten, deren Anbieter ein npm-Paket ausliefert, `npm` und `node`.
set -euo pipefail

here="$(cd "$(dirname "$0")" && pwd)"
root="$(cd "$here/../../.." && pwd)"
stand_ins="$root/tests/agent-contract/stand-ins"
bin=/usr/lib/humanitl/bin
profiles=""
while [ "$#" -gt 0 ]; do
    case "$1" in
    --bin) bin="$(cd "$2" && pwd)"; shift 2 ;;
    --profiles) profiles="$(cd "$2" && pwd)"; shift 2 ;;
    *) echo "usage: walk.sh [--bin DIR] [--profiles DIR]" >&2; exit 2 ;;
    esac
done

ADDR=198.51.100.7
# The values of this run, random: what each stand-in must report having
# read at the place of the real agent (see agent_contract.rs).
rand_hex() { od -An -N"$1" -tx1 /dev/urandom | tr -d ' \n'; }
HOLD=$((1000 + 0x$(rand_hex 2) % 8000))
OWN_KEY="sk-contract-own-$(rand_hex 12)"
MODEL_KEY="sk-contract-model-$(rand_hex 12)"
MARKER="Contract_$(rand_hex 12)"
CONFIG_MARKER="$(rand_hex 16)"
TOKEN_PREFIX=sk-ant-oat01-
VERSION=9.0.1
ENDPOINT=https://llm.contract.test/

say() { printf 'contract: %s\n' "$*"; }
die() {
    printf 'contract: FAILED: %s\n' "$*" >&2
    if [ "${GITHUB_ACTIONS:-}" = true ]; then
        printf '::error title=agent contract::%s\n' "$(printf '%.3000s' "$*" | tr '\n' ' ')" >&2
    fi
    exit 1
}

# --- 1. Eigener Namensraum ----------------------------------------------------
# Derselbe Helfer wie in den Demos: drinnen der eigene Nutzer, nicht root,
# ohne Capabilities, `lo` mit ADDR und offene Ports unter 1024.
# shellcheck source=tests/e2e/lib.sh
E2E_ROOT="$root" . "$root/tests/e2e/lib.sh"
if [ "${CONTRACT_201_IN_NS:-0}" != 1 ]; then
    E2E_FAKE_ADDR=$ADDR e2e_netns_ready
    set -- --bin "$bin"
    [ -n "$profiles" ] && set -- "$@" --profiles "$profiles"
    CONTRACT_201_IN_NS=1
    export CONTRACT_201_IN_NS
    e2e_netns exec "$ADDR" bash "$0" "$@"
fi

# Short, so the proxy socket's path fits `sun_path`.
work="$(mktemp -d /tmp/c201.XXXXXX)"
daemon_pid=""
server_pid=""
cleanup() {
    local pid
    for pid in "$daemon_pid" "$server_pid"; do
        [ -n "$pid" ] || continue
        kill -TERM "$pid" 2> /dev/null || true
        wait "$pid" 2> /dev/null || true
    done
    if [ -n "${CONTRACT_201_KEEP:-}" ]; then
        mkdir -p "$CONTRACT_201_KEEP"
        cp "$work"/*.log "$CONTRACT_201_KEEP/" 2> /dev/null || true
    fi
    rm -rf "$work"
}
trap cleanup EXIT
export HOME="$work/home" XDG_RUNTIME_DIR="$work/run" XDG_DATA_HOME="$work/data" \
    XDG_CONFIG_HOME="$work/config"
mkdir -p "$HOME/project" "$XDG_RUNTIME_DIR" "$XDG_DATA_HOME" "$XDG_CONFIG_HOME/humanitl"
chmod 0700 "$XDG_RUNTIME_DIR"
if [ -n "$profiles" ]; then
    mkdir -p "$XDG_CONFIG_HOME/humanitl/profiles/sandbox"
    cp "$profiles"/*.toml "$XDG_CONFIG_HOME/humanitl/profiles/sandbox/"
fi

h() { "$bin/humanitl" "$@"; }

# --- 2. Test-CA und Stellvertreter-Server --------------------------------------
mapfile -t hosts < <(python3 "$here/standin_server.py" --hosts "$stand_ins")
[ "${#hosts[@]}" -gt 0 ] || die "no stand-in names a host"
sh "$root/tests/e2e/fake-upstream/gen-test-ca.sh" "$work/ca" "${hosts[@]}" ||
    die "openssl could not create the test certificates"
python3 "$here/standin_server.py" --serve "$stand_ins" --addr "$ADDR" \
    --cert "$work/ca/upstream.crt" --key "$work/ca/upstream.key" \
    --log "$work/server.log" > "$work/server-out.log" 2>&1 &
server_pid=$!
for _ in $(seq 100); do
    grep -q READY "$work/server-out.log" 2> /dev/null && break
    sleep 0.1
done
grep -q READY "$work/server-out.log" || die "the stand-in server did not start: $(cat "$work/server-out.log")"

{
    printf '[resolver]\ntest_ca = "%s"\n\n[resolver.overrides]\n' "$work/ca/test-ca.crt"
    for host in "${hosts[@]}"; do
        printf '"%s" = "%s"\n' "$host" "$ADDR"
    done
    printf '\n[hold]\ntimeout_secs = %s\n' "$HOLD"
} > "$XDG_CONFIG_HOME/humanitl/config.toml"

# --- 3. Der Hintergrunddienst und der Doktor ------------------------------------
"$bin/humanitld" --allow-test-ca >> "$work/daemon.log" 2>&1 &
daemon_pid=$!
for _ in $(seq 200); do
    [ -S "$XDG_RUNTIME_DIR/humanitl/daemon.sock" ] && break
    sleep 0.1
done
[ -S "$XDG_RUNTIME_DIR/humanitl/daemon.sock" ] ||
    die "the background service did not come up: $(tail -n 20 "$work/daemon.log")"
say "background service up (pid $daemon_pid)"

h --json doctor > "$work/doctor.json" || true
python3 - "$work/doctor.json" <<'PY' || die "humanitl doctor: $(cat "$work/doctor.json")"
import json, sys
report = json.load(open(sys.argv[1]))
status = {check["id"]: check["status"] for check in report["checks"]}
bad = [f"{name}={status.get(name)}" for name in ("bwrap", "userns", "seccomp", "runtime_dir", "daemon")
       if status.get(name) != "ok"]
print("contract: doctor " + ", ".join(f"{k}={v}" for k, v in sorted(status.items())))
sys.exit(1 if bad else 0)
PY

# --- 4. Jeder Agent --------------------------------------------------------------
# fact FILE KEY: die Werte von `# contract: KEY`, eine Zeile je Vorkommen. Ob
# sie zum Rezept passen (login-args, vendor-source, ...), prüft der Rust-Test
# `agent_contract.rs`; hier werden sie nur gelesen.
fact() { sed -n "s/^# contract: $2 //p" "$1"; }
covers() { fact "$1" covers | tr ' ' '\n' | grep -qx "$2"; }
sum_of() { printf '%s' "$1" | cksum | awk '{print $1 "-" $2}'; }
file_sum() { if [ -f "$1" ]; then cksum < "$1" | awk '{print $1 "-" $2}'; else echo none; fi; }

# hc ID ARGS... — `humanitl ARGS...`, stdout und stderr ins Protokoll, bei
# einem Fehler das Ende des Lauf.
hc() {
    local id="$1"
    shift
    printf '$ humanitl %s\n' "$*" >> "$work/cli.log"
    h "$@" >> "$work/cli.log" 2>&1 < /dev/null ||
        die "$id: humanitl $* failed: $(tail -n 15 "$work/cli.log" | tr -d '\r')"
}
# hk ID KEY ARGS... — dasselbe mit KEY auf stdin.
hk() {
    local id="$1" key="$2"
    shift 2
    printf '$ humanitl %s (key on stdin)\n' "$*" >> "$work/cli.log"
    printf '%s' "$key" | h "$@" >> "$work/cli.log" 2>&1 ||
        die "$id: humanitl $* failed: $(tail -n 15 "$work/cli.log" | tr -d '\r')"
}

# session ID WHAT LINE... — eine Sitzung mit `humanitl run`; das Briefing muss
# `hold.timeout_secs` dieses Laufs nennen, und jede LINE (`own-key <cksum>`)
# muss als `contract: LINE` erscheinen.
session() {
    local id="$1" what="$2" out status=0 line seen secret
    shift 2
    out="$work/$id-$(printf '%s' "$what" | tr ' ' '-').log"
    (cd "$HOME/project" && timeout 120 "$bin/humanitl" run --direct --yes) > "$out.raw" 2>&1 < /dev/null ||
        status=$?
    tr -d '\r' < "$out.raw" > "$out"
    rm -f "$out.raw"
    seen="$(grep '^contract:' "$out" | sed 's/^contract: //' | paste -sd, -)"
    [ "$status" -eq 0 ] || die "$id, $what: humanitl run exited $status: $(tail -n 20 "$out")"
    grep -qx 'contract: ready' "$out" || die "$id, $what: the stand-in never got ready: $(tail -n 20 "$out")"
    grep -q "^contract: briefing .*\b$HOLD\b" "$out" ||
        die "$id, $what: the briefing does not name hold.timeout_secs = $HOLD: $seen"
    for line in "$@"; do
        grep -qxF "contract: $line" "$out" || die "$id, $what: no line \"contract: $line\" in $seen"
    done
    for secret in "$OWN_KEY" "$MODEL_KEY" "$MARKER"; do
        if grep -qF "$secret" "$out"; then
            die "$id, $what: a secret stands in the session's output"
        fi
    done
    say "$id, $what: $seen"
}

# status_of ID PYTHON-EXPRESSION — ein Wert aus `agents status ID --json`
# (`entry` ist der Eintrag des Agenten).
status_of() {
    h --json agents status "$1" 2>> "$work/cli.log" | python3 -c "
import json, sys
entry = json.load(sys.stdin)['agents'][0]
print($2)
"
}

mapfile -t agents < <(h --json agents status 2>> "$work/cli.log" | python3 -c '
import json, sys
for entry in json.load(sys.stdin)["agents"]:
    print(entry["agent"])
')
[ "${#agents[@]}" -gt 0 ] || die "humanitl agents status names no agent"
say "agents of the installed program: ${agents[*]}"

for id in "${agents[@]}"; do
    file="$stand_ins/$id.sh"
    [ -f "$file" ] || die "$id is registered, and there is no stand-in at tests/agent-contract/stand-ins/$id.sh"

    # Nothing of the agent before.
    hc "$id" config set llm.endpoint -
    hc "$id" config set llm.models '[]'
    hc "$id" config set llm.api_key_ref -
    hc "$id" config set agent.adapter "$id"
    # Says on stderr that nothing is installed yet (`AGENT_008`).
    hc "$id" agents source "$id" depot
    hc "$id" config set "agents.$id.install" vendor-script

    # Installation in Isolation.
    h agents install "$id" --yes < /dev/null > "$work/$id-install.log" 2>&1 ||
        die "$id: humanitl agents install failed: $(tail -n 20 "$work/$id-install.log")"
    version="$(status_of "$id" "entry['version']")"
    [ "$version" = "$VERSION" ] || die "$id: installed version $version, the stand-in is $VERSION"
    say "$id: installed $version in isolation"
    if covers "$file" config-dir; then
        config_dir="$XDG_DATA_HOME/humanitl/agents/$id/config"
        [ -d "$config_dir" ] || die "$id: no configuration directory at $config_dir"
        # The depot keeps every entry for its owner alone (`AGENT_013`).
        (umask 077 && printf '%s' "$CONFIG_MARKER" > "$config_dir/contract-201")
    fi

    # Anmeldung in der erklärten Form.
    if [ -n "$(fact "$file" login-args)" ]; then
        set --
        while IFS= read -r line; do
            set -- "$@" --input "${line//\{marker\}/$MARKER}"
        done < <(fact "$file" login-input)
        python3 "$here/drive.py" "$@" -- "$bin/humanitl" agents login "$id" --yes > "$work/$id-login.log" 2>&1 ||
            die "$id: humanitl agents login failed: $(tail -n 20 "$work/$id-login.log" | tr -d '\r')"
        [ "$(status_of "$id" "entry['logged_in']")" = True ] || die "$id: not signed in after the login run"
        # A flow with a browser shows an address to open; the service marks
        # only an address on one of the recipe's sign-in hosts as openable.
        if covers "$file" login:pasted-code || covers "$file" login:device-code; then
            [ "$(status_of "$id" "any(url['openable'] for url in (entry['maintenance'] or {}).get('login_urls', []))")" = True ] ||
                die "$id: the sign-in showed no address on a declared sign-in host: $(status_of "$id" "entry['maintenance']")"
        fi
        # The pasted code is echoed; the token printed from it is masked.
        if covers "$file" token-sign-in && grep -qF "$TOKEN_PREFIX$MARKER" "$work/$id-login.log"; then
            die "$id: the token stands unmasked in the terminal of the sign-in"
        fi
        say "$id: signed in"
    fi

    # Der Zugang, den der Agent ohne Anmeldung hat.
    if covers "$file" model-server; then
        hc "$id" config set llm.endpoint "$ENDPOINT"
        hc "$id" config set llm.models '["contract-model"]'
        hk "$id" "$MODEL_KEY" llm key set
    fi
    own_from_start=no
    if covers "$file" own-key && covers "$file" login:api-key-only && ! covers "$file" model-server; then
        own_from_start=yes
        hk "$id" "$OWN_KEY" agents key set "$id"
    fi

    # What every session must report, from the values of this run.
    credential=""
    if covers "$file" credential-file; then
        stored="$(ls "$XDG_DATA_HOME/humanitl/agents/$id/credentials/" 2> /dev/null | head -n 1)"
        [ -n "$stored" ] || die "$id: no credential file stored after the sign-in"
        credential="$(file_sum "$XDG_DATA_HOME/humanitl/agents/$id/credentials/$stored")"
    fi
    # lines PHASE: the lines of a session in PHASE (base, own-key,
    # own-inference, logged-out).
    lines() {
        local phase="$1" pairs
        covers "$file" config-dir && echo "config-dir $(sum_of "$CONFIG_MARKER")"
        if covers "$file" update-off; then
            pairs="$(fact "$file" update-off)"
            echo "update-off $pairs"
        fi
        if covers "$file" token-sign-in; then
            case "$phase" in
            own-key | logged-out) echo "token none" ;;
            *) echo "token $(sum_of "$TOKEN_PREFIX$MARKER")" ;;
            esac
        fi
        if covers "$file" credential-file; then
            if [ "$phase" = logged-out ]; then echo "credential-file none"; else echo "credential-file $credential"; fi
        fi
        if covers "$file" own-key; then
            if [ "$own_from_start" = yes ] || [ "$phase" = own-key ]; then
                echo "own-key $(sum_of "$OWN_KEY")"
            else
                echo "own-key none"
            fi
        fi
        if covers "$file" model-server; then
            if [ "$phase" = own-inference ]; then echo "model-key none"; else echo "model-key $(sum_of "$MODEL_KEY")"; fi
        fi
    }

    mapfile -t wants < <(lines base)
    session "$id" "session 1" "${wants[@]}"
    session "$id" "session 2" "${wants[@]}"

    if covers "$file" own-key && [ "$own_from_start" = no ]; then
        hk "$id" "$OWN_KEY" agents key set "$id"
        mapfile -t wants < <(lines own-key)
        session "$id" "with its own key" "${wants[@]}"
        hc "$id" agents key remove "$id"
    fi
    if covers "$file" own-inference; then
        hc "$id" config set "agents.$id.inference" own
        mapfile -t wants < <(lines own-inference)
        session "$id" "with its own providers" "${wants[@]}"
        hc "$id" config set "agents.$id.inference" model-server
    fi
    if covers "$file" token-sign-in || covers "$file" credential-file; then
        hc "$id" agents logout "$id"
        mapfile -t wants < <(lines logged-out)
        session "$id" "after the logout" "${wants[@]}"
    fi
done

grep -q " 200$" "$work/server.log" || die "the stand-in server answered nothing"
say "every agent walked its contract: ${agents[*]}"
