#!/usr/bin/env bash
# Test fuer tools/ci-gate.sh (HUM-237) gegen eine nachgestellte Actions-API.
#
# Statt curl liefert ein kleines Skript Antworten aus Dateien
# (HUMANITL_CI_FETCH). Jeder Fall legt fest, was die Abfrage der Laeufe der
# Reihe nach zurueckgibt, und prueft Exit-Code und Ausgabe des Tors.
#
# Mutationsbeweis: CI_GATE=<pfad> prueft eine veraenderte Kopie des Skripts.
# Eine Kopie, die `failure` als gruen meldet oder `success` als rot, muss
# diesen Test rot machen.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
gate="${CI_GATE:-$here/../ci-gate.sh}"

work="$(mktemp -d "${TMPDIR:-/tmp}/ci-gate-test.XXXXXX")"
trap 'rm -rf "$work"' EXIT

sha=0123456789abcdef0123456789abcdef01234567
fails=0

# Die nachgestellte API: Abfragen der Laeufe bekommen runs-1.json,
# runs-2.json, ... in dieser Reihenfolge, die letzte Datei bleibt stehen;
# Abfragen der Jobs bekommen jobs.json, die n-te ab der zweiten jobs-n.json,
# wo es eine gibt (sonst die naechst fruehere); wo jobs-n.rate liegt, trifft
# die n-te die Ratengrenze mit dessen Inhalt als Sekunden. Wo runs-N.fail liegt,
# scheitert die N-te Abfrage wie curl bei einem HTTP-Fehler.
cat > "$work/fetch" << 'EOF'
#!/usr/bin/env bash
set -euo pipefail
dir="$CI_GATE_FAKE"
echo "$1" >> "$dir/urls"
case "$1" in
  */actions/workflows/*/runs\?*)
    n=$(($(cat "$dir/count" 2> /dev/null || echo 0) + 1))
    echo "$n" > "$dir/count"
    [[ -f "$dir/runs-$n.fail" ]] && exit 22
    [[ -f "$dir/runs-$n.rate" ]] && { cat "$dir/runs-$n.rate"; exit 75; }
    f="$dir/runs-$n.json"
    while [[ ! -f "$f" && $n -gt 1 ]]; do n=$((n - 1)); f="$dir/runs-$n.json"; done
    [[ -f "$f" ]] && cat "$f" || exit 22
    ;;
  */actions/runs/*/jobs\?*)
    [[ -f "$dir/jobs.fail" ]] && exit 22
    # jobs.rate: die erste Abfrage der Jobs trifft die Ratengrenze.
    if [[ -f "$dir/jobs.rate" ]]; then
      mv "$dir/jobs.rate" "$dir/jobs.rate.used"
      echo 0
      exit 75
    fi
    n=$(($(cat "$dir/jobs-count" 2> /dev/null || echo 0) + 1))
    echo "$n" > "$dir/jobs-count"
    [[ -f "$dir/jobs-$n.rate" ]] && { cat "$dir/jobs-$n.rate"; exit 75; }
    while [[ ! -f "$dir/jobs-$n.json" && $n -gt 1 ]]; do n=$((n - 1)); done
    if [[ $n -gt 1 ]]; then cat "$dir/jobs-$n.json"; else cat "$dir/jobs.json"; fi
    ;;
  *) exit 22 ;;
esac
EOF
chmod +x "$work/fetch"

run_json() { # id status conclusion [run_number] [attempt] [head_branch]
  printf '{"id": %s, "status": "%s", "conclusion": %s, "run_number": %s, "run_attempt": %s, "head_branch": "%s", "html_url": "https://example.invalid/runs/%s"}' \
    "$1" "$2" "$3" "${4:-1}" "${5:-1}" "${6:-hum-1-x}" "$1"
}

jobs_green='{"jobs": [
  {"name": "rust-test", "conclusion": "success", "steps": []},
  {"name": "goldens", "conclusion": "success", "steps": []}]}'
jobs_red='{"jobs": [
  {"name": "rust-test", "conclusion": "success", "steps": []},
  {"name": "flutter-analyze-test", "conclusion": "failure", "steps": [
    {"number": 9, "name": "Analyze", "conclusion": "success"},
    {"number": 10, "name": "Test", "conclusion": "failure"},
    {"number": 11, "name": "Design system package", "conclusion": "skipped"}]}]}'

# case <name> <erwarteter exit> <muster in der ausgabe> <timeout> -- <runs-1> [<runs-2> ...]
case_() {
  local name="$1" want="$2" pattern="$3" limit="$4"
  shift 5
  local dir="$work/$name"
  mkdir -p "$dir"
  local i=1
  for body in "$@"; do
    if [[ "$body" == RATE* ]]; then
      printf '%s' "${body#RATE}" > "$dir/runs-$i.rate"
    elif [[ "$body" == "FAIL" ]]; then
      : > "$dir/runs-$i.fail"
    else
      printf '%s' "$body" > "$dir/runs-$i.json"
    fi
    i=$((i + 1))
  done
  printf '%s' "${JOBS:-$jobs_green}" > "$dir/jobs.json"
  [[ -z "${JOBS_LATER:-}" ]] || printf '%s' "$JOBS_LATER" > "$dir/jobs-2.json"
  # JOBS_RATE_FROM=n: die Abfragen n und n+1 der Jobs treffen die Ratengrenze.
  if [[ -n "${JOBS_RATE_FROM:-}" ]]; then
    printf 5 > "$dir/jobs-$JOBS_RATE_FROM.rate"
    printf 5 > "$dir/jobs-$((JOBS_RATE_FROM + 1)).rate"
  fi
  [[ -z "${JOBS_FAIL:-}" ]] || : > "$dir/jobs.fail"
  [[ -z "${JOBS_RATE:-}" ]] || : > "$dir/jobs.rate"
  local out rc=0
  out="$(CI_GATE_FAKE="$dir" HUMANITL_CI_FETCH="$work/fetch" HUMANITL_CI_REPO=owner/name \
    HUMANITL_CI_POLL=0 HUMANITL_CI_FIRST_WAIT="${FIRST_WAIT:-0}" HUMANITL_CI_BRANCH="${BRANCH:-}" HUMANITL_CI_SETTLE="${SETTLE:-0}" \
    HUMANITL_CI_EVERY_JOB="${EVERY:-0}" HUMANITL_CI_MAY_SKIP="${SKIP:-}" HUMANITL_CI_EVENT="${EVENT:-}" \
    "$gate" "${REF:-$sha}" "$limit" 2>&1)" || rc=$?
  printf '%s\n' "$out" > "$dir/out"
  if [[ "$rc" -ne "$want" ]]; then
    echo "FAIL $name: exit $rc, erwartet $want"
    sed 's/^/    /' <<< "$out"
    fails=$((fails + 1))
  elif [[ -n "$pattern" ]] && ! grep -qE -- "$pattern" <<< "$out"; then
    echo "FAIL $name: Ausgabe ohne /$pattern/"
    sed 's/^/    /' <<< "$out"
    fails=$((fails + 1))
  else
    echo "ok   $name"
  fi
}

runs() { printf '{"workflow_runs": [%s]}' "$(IFS=,; echo "$*")"; }

case_ success 0 'gruen' 60 -- \
  "$(runs "$(run_json 7 completed '"success"')")"

JOBS="$jobs_red" case_ failure 1 'step 10 "Test": failure' 60 -- \
  "$(runs "$(run_json 7 completed '"failure"')")"

# Der rote Job wird genannt, der gruene nicht als Fehler.
JOBS="$jobs_red" case_ failure_names_the_job 1 'flutter-analyze-test: failure' 60 -- \
  "$(runs "$(run_json 7 completed '"failure"')")"

case_ waits_until_completed 0 'Lauf 7 ist in_progress' 60 -- \
  '{"workflow_runs": []}' \
  "$(runs "$(run_json 7 queued null)")" \
  "$(runs "$(run_json 7 in_progress null)")" \
  "$(runs "$(run_json 7 completed '"success"')")"

case_ no_run_is_no_verdict 3 'kein Urteil' 0 -- \
  '{"workflow_runs": []}'

case_ running_past_the_limit_is_no_verdict 3 'kein Urteil' 0 -- \
  "$(runs "$(run_json 7 in_progress null)")"

case_ cancelled_is_no_verdict 3 'cancelled' 60 -- \
  "$(runs "$(run_json 7 completed '"cancelled"')")"

case_ timed_out_is_red 1 'rot' 60 -- \
  "$(runs "$(run_json 7 completed '"timed_out"')")"

# Ein erneut gestarteter Lauf zaehlt, nicht sein roter Vorgaenger.
case_ rerun_wins 0 'Lauf 8: success' 60 -- \
  "$(runs "$(run_json 7 completed '"failure"' 5 1)" "$(run_json 8 completed '"success"' 5 2)")"

# Und ein juengerer roter Lauf schlaegt einen aelteren gruenen.
case_ newest_red_wins 1 'Lauf 9: failure' 60 -- \
  "$(runs "$(run_json 9 completed '"failure"' 6 1)" "$(run_json 8 completed '"success"' 5 1)")"

case_ first_fetch_error 2 'API nicht lesbar' 60 -- FAIL

case_ later_fetch_error_waits 0 'erneut' 60 -- \
  "$(runs "$(run_json 7 in_progress null)")" FAIL \
  "$(runs "$(run_json 7 completed '"success"')")"

REF=no-such-ref-hum237 case_ unknown_ref 2 'kein Commit' 60 -- \
  "$(runs "$(run_json 7 completed '"success"')")"

# Ratengrenze bei der ersten Abfrage: kein Fehler, sondern Warten.
case_ rate_limit_waits 0 'Ratengrenze' 60 -- \
  RATE0 "$(runs "$(run_json 7 completed '"success"')")"

# Die Jobliste scheitert nach dem Ende des Laufs: Ein roter Lauf bleibt rot,
# ein gruener hat kein Urteil, weil niemand sieht, ob seine uebersprungenen
# Jobs nach der Pfadregel uebersprungen wurden (HUM-424).
JOBS_FAIL=1 case_ jobs_fetch_fails_green_no_verdict 3 'Jobliste des Laufs 7 fehlt' 60 -- \
  "$(runs "$(run_json 7 completed '"success"')")"
JOBS_RATE=1 case_ jobs_rate_limit_waits_without_every_job 0 'warte 0s auf die Jobliste' 60 -- \
  "$(runs "$(run_json 7 completed '"success"')")"
JOBS_FAIL=1 case_ jobs_fetch_fails_red 1 'rot' 60 -- \
  "$(runs "$(run_json 7 completed '"failure"')")"

# Nach einer ersten Abfrage ohne fertigen Lauf wartet das Tor laenger.
t0=$(date +%s)
FIRST_WAIT=2 case_ first_wait_is_longer 0 'gruen' 60 -- \
  "$(runs "$(run_json 7 in_progress null)")" \
  "$(runs "$(run_json 7 completed '"success"')")"
if (($(date +%s) - t0 >= 2)); then
  echo "ok   first_wait_took_its_time"
else
  echo "FAIL first_wait_took_its_time"
  fails=$((fails + 1))
fi

# HUM-363: Derselbe Commit hat einen gruenen Probelauf auf release-dry/0.0.3,
# aber noch keinen Lauf des Tags v0.0.3. Mit dem Filter auf den Tag ist das
# kein Urteil; ohne ihn waere es gruen, bevor der Tag-Lauf ueberhaupt begann.
dry_green="$(run_json 7 completed '"success"' 5 1 release-dry/0.0.3)"
BRANCH=v0.0.3 case_ branch_filter_ignores_other_branch 3 'kein Urteil' 0 -- \
  "$(runs "$dry_green")"
BRANCH=v0.0.3 case_ branch_filter_takes_its_run 1 'Lauf 8: failure' 60 -- \
  "$(runs "$(run_json 8 completed '"failure"' 6 1 v0.0.3)" "$dry_green")"
BRANCH=release-dry/0.0.3 case_ branch_filter_dry 0 'Lauf 7: success' 60 -- \
  "$(runs "$(run_json 8 in_progress null 6 1 v0.0.3)" "$dry_green")"
if grep -q "&branch=release-dry%2F0.0.3" "$work/branch_filter_dry/urls"; then
  echo "ok   branch_filter_in_url"
else
  echo "FAIL branch_filter_in_url"
  sed 's/^/    /' "$work/branch_filter_dry/urls"
  fails=$((fails + 1))
fi
if ! grep -q "branch=" "$work/success/urls"; then
  echo "ok   no_branch_no_filter"
else
  echo "FAIL no_branch_no_filter"
  fails=$((fails + 1))
fi

# HUM-363: Unter HUMANITL_CI_EVERY_JOB=1 macht ein uebersprungener Job einen
# gruenen Lauf rot; nur die in HUMANITL_CI_MAY_SKIP genannten duerfen
# uebersprungen sein. Ohne Jobliste gibt es kein Urteil.
jobs_dry='{"jobs": [
  {"name": "guard", "conclusion": "success", "steps": []},
  {"name": "check-rpm", "conclusion": "success", "steps": []},
  {"name": "release", "conclusion": "skipped", "steps": []}]}'
jobs_guard_skipped='{"jobs": [
  {"name": "guard", "conclusion": "skipped", "steps": []},
  {"name": "check-rpm", "conclusion": "skipped", "steps": []},
  {"name": "release", "conclusion": "skipped", "steps": []}]}'
green_run="$(runs "$(run_json 7 completed '"success"')")"
EVERY=1 SKIP=release JOBS="$jobs_dry" case_ every_job_allows_named_skip 0 'gruen' 60 -- "$green_run"
EVERY=1 JOBS="$jobs_dry" case_ every_job_refuses_unnamed_skip 1 'release: skipped' 60 -- "$green_run"
EVERY=1 SKIP=release JOBS="$jobs_guard_skipped" case_ every_job_skipped_guard_is_red 1 'guard: skipped' 60 -- "$green_run"
# Seit HUM-424 auch ohne HUMANITL_CI_EVERY_JOB: Ein uebersprungener Job, den
# keine Pfadregel deckt, macht einen gruenen Lauf rot.
JOBS="$jobs_guard_skipped" case_ without_every_job_unexplained_skip_is_red 1 'guard: skipped, nicht nach der Pfadregel' 60 -- "$green_run"
EVERY=1 JOBS='{"jobs": []}' case_ every_job_no_jobs_is_red 1 'keine Jobs' 60 -- "$green_run"
EVERY=1 JOBS_FAIL=1 case_ every_job_without_job_list_no_verdict 3 'Jobliste' 60 -- "$green_run"
# Die Jobliste trifft einmal die Ratengrenze: warten und erneut fragen, statt
# ohne Urteil aufzugeben.
EVERY=1 SKIP=release JOBS="$jobs_dry" JOBS_RATE=1 case_ every_job_jobs_rate_limit_waits 0 'warte 0s auf die Jobliste' 60 -- "$green_run"
EVERY=1 JOBS="$jobs_red" case_ every_job_red_run_stays_red 1 'rot \(failure\)' 60 -- \
  "$(runs "$(run_json 7 completed '"failure"')")"

# HUM-424: Pfadregel. Der Job changes zeichnet mit einem gelaufenen Schritt
# `skip <job>` auf, welche Jobs er auslaesst; nur diese duerfen `skipped` sein.
# path_jobs <ergebnis von changes> <ergebnis des Schritts skip rust-test>
#   <ergebnis von rust-test>
# Die Schritte `skip macos` und `skip e2e` enden wie changes selbst (success,
# sonst skipped); macos und e2e sind immer uebersprungen.
path_jobs() {
  local other=skipped
  [[ "$1" == success ]] && other=success
  printf '{"jobs": [
  {"name": "changes", "conclusion": "%s", "steps": [
    {"number": 1, "name": "Set up job", "conclusion": "success"},
    {"number": 3, "name": "Areas this push touches", "conclusion": "%s"},
    {"number": 4, "name": "skip rust-test", "conclusion": "%s"},
    {"number": 5, "name": "skip macos", "conclusion": "%s"},
    {"number": 6, "name": "skip e2e", "conclusion": "%s"}]},
  {"name": "lint", "conclusion": "success", "steps": []},
  {"name": "rust-test", "conclusion": "%s", "steps": []},
  {"name": "macos", "conclusion": "skipped", "steps": []},
  {"name": "e2e", "conclusion": "skipped", "steps": []}]}' \
    "$1" "$1" "$2" "$other" "$other" "$3"
}
red_run="$(runs "$(run_json 7 completed '"failure"')")"
# Ein Push nur unter website/: changes laesst alle schweren Jobs aus, gruen.
JOBS="$(path_jobs success success skipped)" case_ path_website_only_is_green 0 \
  'nach der Pfadregel uebersprungen: e2e macos rust-test' 60 -- "$green_run"
JOBS="$(path_jobs success success skipped)" case_ path_website_only_says_green 0 'gruen' 60 -- "$green_run"
# changes scheitert: Die schweren Jobs sind uebersprungen, der Lauf ist rot.
JOBS="$(path_jobs failure skipped skipped)" case_ path_changes_failed_is_red 1 'changes: failure' 60 -- "$red_run"
# Selbst wenn der Lauf gruen hiesse: ohne erfolgreiches changes keine Pfadregel.
JOBS="$(path_jobs failure skipped skipped)" case_ path_changes_failed_green_run_is_red 1 \
  'rust-test: skipped, nicht nach der Pfadregel' 60 -- "$green_run"
# Auch wenn der Schritt `skip rust-test` noch lief und changes erst danach
# scheiterte: Ein gescheitertes changes erlaubt nichts.
JOBS="$(path_jobs failure success skipped)" case_ path_changes_failed_after_plan_is_red 1 \
  'rust-test: skipped, nicht nach der Pfadregel' 60 -- "$green_run"
# rust-test ist uebersprungen, obwohl sein Bereich sich geaendert hat (der
# Schritt `skip rust-test` lief nicht): rot.
JOBS="$(path_jobs success skipped skipped)" case_ path_skip_despite_change_is_red 1 \
  'rust-test: skipped, nicht nach der Pfadregel' 60 -- "$green_run"
# Lief der Job trotz Schritt `skip`, schadet das nicht.
JOBS="$(path_jobs success success success)" case_ path_job_ran_anyway_is_green 0 'gruen' 60 -- "$green_run"
# Unter HUMANITL_CI_EVERY_JOB=1 (tools/release.sh) ist ein Lauf mit
# Pfadregel-Spruengen kein voller Lauf: Exit 4, weder 0 noch 1.
EVERY=1 JOBS="$(path_jobs success success skipped)" case_ every_job_path_skip_is_partial 4 'kein voller Lauf' 60 -- "$green_run"
EVERY=1 JOBS="$(path_jobs success skipped skipped)" case_ every_job_unexplained_skip_stays_red 1 'rust-test: skipped' 60 -- "$green_run"
# Der Sammeljob ci-ok ist ein gewoehnlicher Job: uebersprungen oder rot, rot.
jobs_ci_ok_skipped='{"jobs": [{"name": "lint", "conclusion": "success", "steps": []},
  {"name": "ci-ok", "conclusion": "skipped", "steps": []}]}'
JOBS="$jobs_ci_ok_skipped" case_ ci_ok_skipped_is_red 1 'ci-ok: skipped' 60 -- "$green_run"
# #165: Der Lauf ist schon success, ci-ok steht in der (gecachten) Jobliste
# aber noch auf in_progress. Das Tor wartet, holt die Liste mit frischem
# Parameter neu und endet gruen, sobald ci-ok fertig ist. Die kurze Frist
# begrenzt eine Kopie ohne neue Abfrage (Mutationsbeweis) auf wenige Sekunden.
jobs_ci_ok_running='{"jobs": [{"name": "lint", "conclusion": "success", "steps": []},
  {"name": "ci-ok", "status": "in_progress", "conclusion": null, "steps": []}]}'
jobs_ci_ok_green='{"jobs": [{"name": "lint", "conclusion": "success", "steps": []},
  {"name": "ci-ok", "status": "completed", "conclusion": "success", "steps": []}]}'
JOBS="$jobs_ci_ok_running" JOBS_LATER="$jobs_ci_ok_green" case_ settling_job_then_green 0 'gruen' 5 -- "$green_run"
JOBS="$jobs_ci_ok_running" JOBS_LATER="$jobs_ci_ok_green" case_ settling_job_is_named 0 \
  'run green, job ci-ok still in_progress; checking again in 0s' 5 -- "$green_run"
JOBS="$jobs_ci_ok_running" JOBS_LATER="$jobs_ci_ok_green" EVERY=1 case_ settling_job_every_job_green 0 'gruen' 5 -- "$green_run"
if grep -qE '/actions/runs/7/jobs\?per_page=100&fresh=[0-9]+-1$' "$work/settling_job_then_green/urls" \
  && [[ "$(grep -c '/actions/runs/7/jobs' "$work/settling_job_then_green/urls")" -eq 2 ]]; then
  echo "ok   settling_job_refetch_bypasses_cache"
else
  echo "FAIL settling_job_refetch_bypasses_cache"
  sed 's/^/    /' "$work/settling_job_then_green/urls"
  fails=$((fails + 1))
fi
# Die Jobliste steht nur einmal in der Ausgabe, in ihrer letzten Fassung;
# tools/release.sh (explain_red_tag_run) liest sie dort.
if [[ "$(grep -c '^  ci-ok: ' "$work/settling_job_then_green/out")" -eq 1 ]] \
  && grep -q '^  ci-ok: success$' "$work/settling_job_then_green/out"; then
  echo "ok   settling_job_listed_once"
else
  echo "FAIL settling_job_listed_once"
  sed 's/^/    /' "$work/settling_job_then_green/out"
  fails=$((fails + 1))
fi
# Die Frist laeuft waehrend des Wartens ab (Frist 2 s, Wartezeit 5 s, nap
# kuerzt auf die Frist): rot ohne erneute Abfrage, auch wenn die naechste
# Liste gruen waere.
SETTLE=5 JOBS="$jobs_ci_ok_running" JOBS_LATER="$jobs_ci_ok_green" case_ settling_deadline_during_wait_is_red 1 \
  '^  ci-ok: in_progress$' 2 -- "$green_run"
if [[ "$(grep -c '/actions/runs/7/jobs' "$work/settling_deadline_during_wait_is_red/urls")" -eq 1 ]]; then
  echo "ok   settling_deadline_no_refetch"
else
  echo "FAIL settling_deadline_no_refetch"
  sed 's/^/    /' "$work/settling_deadline_during_wait_is_red/urls"
  fails=$((fails + 1))
fi
# Die erneute Abfrage trifft bis nach der Frist die Ratengrenze: rot mit der
# zuletzt gesehenen Liste, nicht Exit 3.
JOBS_RATE_FROM=2 JOBS="$jobs_ci_ok_running" case_ settling_rate_limit_past_deadline_is_red 1 \
  '^  ci-ok: in_progress$' 2 -- "$green_run"
# Bleibt ci-ok bis zur Frist unfertig, ist das rot, mit Grund.
JOBS="$jobs_ci_ok_running" case_ settling_job_past_the_limit_is_red 1 \
  'bei Ablauf der Frist \(0s\) ist nicht jeder Job fertig' 0 -- "$green_run"
JOBS="$jobs_ci_ok_running" case_ settling_job_past_the_limit_names_it 1 '^  ci-ok: in_progress$' 0 -- "$green_run"
# Ein fertiger roter Job macht den Lauf sofort rot, auch wenn ci-ok noch laeuft.
jobs_red_and_running='{"jobs": [{"name": "lint", "conclusion": "failure", "steps": []},
  {"name": "ci-ok", "status": "queued", "conclusion": null, "steps": []}]}'
JOBS="$jobs_red_and_running" JOBS_LATER="$jobs_ci_ok_green" case_ finished_red_job_is_red_at_once 1 \
  'lint: failure' 60 -- "$green_run"
if [[ "$(grep -c '/actions/runs/7/jobs' "$work/finished_red_job_is_red_at_once/urls")" -eq 1 ]]; then
  echo "ok   finished_red_job_no_refetch"
else
  echo "FAIL finished_red_job_no_refetch"
  fails=$((fails + 1))
fi
# Rueckfall-Paar unter HUMANITL_CI_EVERY_JOB=1: ein Job fertig rot, der
# andere noch in der Schlange. Rot sofort, ohne erneute Abfrage.
jobs_pair_red_queued='{"jobs": [{"name": "guard", "conclusion": "success", "steps": []},
  {"name": "build-macos", "conclusion": "failure", "runner_name": "r", "steps": []},
  {"name": "build-macos-fallback", "status": "queued", "conclusion": null, "steps": []}]}'
jobs_pair_green='{"jobs": [{"name": "guard", "conclusion": "success", "steps": []},
  {"name": "build-macos", "conclusion": "success", "runner_name": "r", "steps": []},
  {"name": "build-macos-fallback", "conclusion": "skipped", "steps": []}]}'
EVERY=1 JOBS="$jobs_pair_red_queued" JOBS_LATER="$jobs_pair_green" case_ pair_red_and_queued_is_red_at_once 1 \
  'build-macos/build-macos-fallback: failure/queued' 5 -- "$green_run"
if [[ "$(grep -c '/actions/runs/7/jobs' "$work/pair_red_and_queued_is_red_at_once/urls")" -eq 1 ]]; then
  echo "ok   pair_red_and_queued_no_refetch"
else
  echo "FAIL pair_red_and_queued_no_refetch"
  fails=$((fails + 1))
fi
# Ein unfertiger Job rettet unter HUMANITL_CI_EVERY_JOB=1 keinen roten Lauf.
EVERY=1 JOBS='{"jobs": [{"name": "build-macos", "conclusion": "cancelled", "runner_name": "", "steps": []},
  {"name": "build-macos-fallback", "conclusion": "success", "runner_name": "r", "steps": []},
  {"name": "release", "status": "in_progress", "conclusion": null, "steps": []}]}' \
  case_ settling_job_rescues_nothing 1 'rot \(failure\)' 60 -- "$red_run"
# Ein neutraler Job zaehlt nur ohne HUMANITL_CI_EVERY_JOB als gruen.
jobs_neutral='{"jobs": [{"name": "lint", "conclusion": "neutral", "steps": []}]}'
JOBS="$jobs_neutral" case_ neutral_is_green 0 'gruen' 60 -- "$green_run"
EVERY=1 JOBS="$jobs_neutral" case_ every_job_neutral_is_red 1 'lint: neutral' 60 -- "$green_run"

# HUM-531: Rueckfall-Paare <job> und <job>-fallback in release.yml. Genau
# einer gruen, der andere uebersprungen oder ohne Runner (cancelled, kein
# runner_name, kein begonnener Schritt). Ein Lauf, in dem ein Job ohne Runner
# blieb, endet bei GitHub mit failure; mit gruenem Rueckfall zaehlt er unter
# HUMANITL_CI_EVERY_JOB=1 als gruen.
# fb_jobs <build-macos> <build-macos-fallback> <check-macos> <check-macos-fallback>
#   jedes Ergebnis ist success, skipped, failure, lost (cancelled ohne Runner)
#   oder began (cancelled ohne Runner, aber ein Schritt hatte begonnen)
fb_job() {
  case "$2" in
    lost) printf '{"name": "%s", "conclusion": "cancelled", "runner_name": "", "steps": []}' "$1" ;;
    began) printf '{"name": "%s", "conclusion": "cancelled", "runner_name": "", "steps": [{"number": 1, "name": "Set up job", "conclusion": "cancelled", "started_at": "2026-11-17T16:00:01Z"}]}' "$1" ;;
    *) printf '{"name": "%s", "conclusion": "%s", "runner_name": "GitHub Actions 1", "steps": []}' "$1" "$2" ;;
  esac
}
fb_jobs() {
  printf '{"jobs": [{"name": "guard", "conclusion": "success", "steps": []},
  {"name": "classify-macos", "conclusion": "success", "steps": []},
  %s, %s, %s, %s,
  {"name": "release", "conclusion": "%s", "steps": []}]}' \
    "$(fb_job build-macos "$1")" "$(fb_job build-macos-fallback "$2")" \
    "$(fb_job check-macos "$3")" "$(fb_job check-macos-fallback "$4")" "${5:-skipped}"
}
EVERY=1 SKIP=release JOBS="$(fb_jobs success skipped success skipped)" case_ fallback_unused_is_green 0 'gruen' 60 -- "$green_run"
# Der Tag-Lauf von v0.4.0 mit Rueckfall: rot bei GitHub, gruen hier, und der
# Job ohne Runner wird als solcher genannt.
EVERY=1 JOBS="$(fb_jobs lost success skipped success success)" case_ fallback_rescues_red_run 0 \
  'gruen ist der Rueckfall fuer: build-macos check-macos' 60 -- "$red_run"
EVERY=1 JOBS="$(fb_jobs lost success skipped success success)" case_ fallback_names_lost_job 0 \
  'build-macos: cancelled, ohne Runner' 60 -- "$red_run"
# Nur die Pruefung fiel auf den Rueckfall.
EVERY=1 JOBS="$(fb_jobs success skipped lost success success)" case_ fallback_check_only_is_green 0 'gruen' 60 -- "$red_run"
# Schalter des Probelaufs: Hauptpfad uebersprungen, der Lauf ist gruen.
EVERY=1 SKIP=release JOBS="$(fb_jobs skipped success skipped success)" case_ fallback_forced_is_green 0 'gruen' 60 -- "$green_run"
# Ohne Runner und ohne Rueckfall (Abbruch von Hand in der Schlange): rot.
EVERY=1 JOBS="$(fb_jobs lost skipped skipped skipped)" case_ lost_without_fallback_is_red 1 \
  'rot \(failure\)' 60 -- "$red_run"
# Codefehler auf macOS: rot, auch wenn ein Rueckfall gruen waere.
EVERY=1 JOBS="$(fb_jobs failure success skipped success success)" case_ failure_with_fallback_is_red 1 \
  'rot \(failure\)' 60 -- "$red_run"
# Abgebrochen, nachdem ein Schritt begann: kein Fall fuer den Rueckfall.
EVERY=1 JOBS="$(fb_jobs began success skipped success success)" case_ began_with_fallback_is_red 1 \
  'rot \(failure\)' 60 -- "$red_run"
# Beide Pfade gruen ist kein Rueckfall, sondern ein Fehler im Workflow.
EVERY=1 SKIP=release JOBS="$(fb_jobs success success success skipped)" case_ both_paths_green_is_red 1 \
  'build-macos/build-macos-fallback: success/success' 60 -- "$green_run"
# Der Rueckfall scheitert: rot.
EVERY=1 JOBS="$(fb_jobs lost failure skipped skipped)" case_ fallback_failed_is_red 1 'rot \(failure\)' 60 -- "$red_run"
# Ein anderer Job ist rot: Der Rueckfall rettet den Lauf nicht.
EVERY=1 JOBS="$(fb_jobs lost success skipped success failure)" case_ fallback_other_red_is_red 1 'rot \(failure\)' 60 -- "$red_run"
# Ohne HUMANITL_CI_EVERY_JOB bleibt ein roter Lauf rot.
JOBS="$(fb_jobs lost success skipped success success)" case_ fallback_needs_every_job 1 'rot \(failure\)' 60 -- "$red_run"
# Der volle Lauf von Hand: HUMANITL_CI_EVENT waehlt die Laeufe.
EVENT=workflow_dispatch case_ event_dispatch 0 'gruen' 60 -- "$green_run"
if grep -q "runs?head_sha=$sha&event=workflow_dispatch&" "$work/event_dispatch/urls"; then
  echo "ok   event_in_url"
else
  echo "FAIL event_in_url"
  sed 's/^/    /' "$work/event_dispatch/urls"
  fails=$((fails + 1))
fi
EVENT='push&x=1' case_ event_refuses_garbage 2 'kein Ereignis' 60 -- "$green_run"

# Der Weg ueber curl, mit einem nachgestellten curl im PATH: Er schreibt die
# Koepfe und den Koerper aus Dateien in die Ziele von -D und -o und gibt den
# Status aus; die n-te Anfrage bekommt code-n, headers-n, body-n.
mkdir -p "$work/bin"
cat > "$work/bin/curl" << 'EOF'
#!/usr/bin/env bash
dir="$CI_GATE_CURL"
n=$(($(cat "$dir/count" 2> /dev/null || echo 0) + 1))
echo "$n" > "$dir/count"
hdr="" out=""
while [[ $# -gt 0 ]]; do
  case "$1" in
    -D) hdr="$2"; shift ;;
    -o) out="$2"; shift ;;
    -H) echo "$2" >> "$dir/request-headers" ;;
  esac
  shift
done
cp "$dir/headers-$n" "$hdr" 2> /dev/null || : > "$hdr"
cp "$dir/body-$n" "$out" 2> /dev/null || : > "$out"
cat "$dir/code-$n"
EOF
chmod +x "$work/bin/curl"

# curl_case <name> <exit> <muster> -- <code:kopfzeilen|...> ...
# Jede Antwort ist "code" oder "code|Kopf: Wert|Kopf: Wert"; der Koerper ist
# fuer Laeufe ein fertiger gruener Lauf, fuer Jobs die gruene Liste.
curl_case() {
  local name="$1" want="$2" pattern="$3"
  shift 4
  local dir="$work/curl-$name" i=1 spec code
  mkdir -p "$dir"
  for spec in "$@"; do
    code="${spec%%|*}"
    echo "$code" > "$dir/code-$i"
    : > "$dir/headers-$i"
    if [[ "$spec" == *"|"* ]]; then
      tr '|' '\n' <<< "${spec#*|}" > "$dir/headers-$i"
    fi
    if [[ "$code" == 200 ]]; then
      if [[ $i -eq $# ]]; then
        printf '%s' "$jobs_green" > "$dir/body-$i"
      else
        runs "$(run_json 7 completed '"success"')" > "$dir/body-$i"
      fi
    fi
    i=$((i + 1))
  done
  local out rc=0
  out="$(PATH="$work/bin:$PATH" CI_GATE_CURL="$dir" HUMANITL_CI_REPO=owner/name \
    HUMANITL_CI_POLL=0 HUMANITL_CI_FIRST_WAIT=0 HUMANITL_CI_TOKEN="${TOKEN:-}" GITHUB_TOKEN= \
    "$gate" "$sha" 60 2>&1)" || rc=$?
  if [[ "$rc" -ne "$want" ]] || ! grep -qE -- "$pattern" <<< "$out"; then
    echo "FAIL $name: exit $rc, erwartet $want, muster /$pattern/"
    sed 's/^/    /' <<< "$out"
    fails=$((fails + 1))
  else
    echo "ok   $name"
  fi
}

TOKEN=secret-hum237 curl_case curl_green 0 'gruen' -- 200 200
if grep -qx "Authorization: Bearer secret-hum237" "$work/curl-curl_green/request-headers"; then
  echo "ok   curl_sends_token"
else
  echo "FAIL curl_sends_token"
  fails=$((fails + 1))
fi
curl_case curl_no_token_no_header 0 'gruen' -- 200 200
if ! grep -q "Authorization" "$work/curl-curl_no_token_no_header/request-headers"; then
  echo "ok   curl_without_token_sends_none"
else
  echo "FAIL curl_without_token_sends_none"
  fails=$((fails + 1))
fi
curl_case curl_403_rate_limit 0 'Ratengrenze' -- \
  "403|x-ratelimit-remaining: 0|x-ratelimit-reset: 0" 200 200
curl_case curl_429_retry_after 0 'warte 0s' -- "429|retry-after: 0" 200 200
curl_case curl_403_forbidden 2 'HTTP 403' -- "403|x-ratelimit-remaining: 41" 200 200
curl_case curl_404 2 'HTTP 404' -- 404 200 200

# Die Abfrage nennt Repository, Workflow, genau diese SHA und nur Push-Laeufe.
if grep -q "/repos/owner/name/actions/workflows/ci.yml/runs?head_sha=$sha&event=push" "$work/success/urls"; then
  echo "ok   url_names_repo_workflow_and_sha"
else
  echo "FAIL url_names_repo_workflow_and_sha"
  sed 's/^/    /' "$work/success/urls"
  fails=$((fails + 1))
fi

if [[ "$fails" -ne 0 ]]; then
  echo "ci_gate_test: $fails Fall/Faelle rot" >&2
  exit 1
fi
echo "ci_gate_test: alle Faelle gruen"
