#!/usr/bin/env bash
set -euo pipefail

if [ "$#" -lt 2 ] || [ "$1" != "--" ]; then
  echo "usage: $0 -- <command> [args...]" >&2
  exit 2
fi
shift

attempts="${MACOS_BUILD_ATTEMPTS:-3}"
delay="${MACOS_BUILD_RETRY_DELAY_SECONDS:-30}"
log_prefix="${MACOS_BUILD_LOG_PREFIX:-tauri-build}"

if ! [[ "$attempts" =~ ^[1-9][0-9]*$ ]]; then
  echo "::error::MACOS_BUILD_ATTEMPTS must be a positive integer" >&2
  exit 2
fi
if ! [[ "$delay" =~ ^[0-9]+$ ]]; then
  echo "::error::MACOS_BUILD_RETRY_DELAY_SECONDS must be a non-negative integer" >&2
  exit 2
fi

transient_reason() {
  local log="$1"
  local marker_line marker_number fragment result_json parsed status failure_class
  marker_line="$(grep -n '^\[macos-sign-result\] ' "$log" | tail -n 1 || true)"
  if [ -n "$marker_line" ]; then
    marker_number="${marker_line%%:*}"
    fragment="${marker_line#*:}"
    result_json="${fragment#\[macos-sign-result\] }"
    parsed="$(printf '%s' "$result_json" | signing_result_status || printf 'invalid\t')"
    IFS=$'\t' read -r status failure_class <<< "$parsed"
    if [ "$status" = "failed" ]; then
      if [ "$failure_class" = "transient-timestamp" ]; then
        echo "codesign timestamp service failure"
        return 0
      fi
      return 1
    fi
    if [ "$status" = "success" ]; then
      if tail -n "+$((marker_number + 1))" "$log" | grep -Eq 'NSURLErrorDomain Code=-(1001|1003|1004|1005|1006|1008|1009|1011)|failed to notarize app.*(timed out|The network connection was lost|Internet connection appears to be offline|Could not connect to the server)' >/dev/null; then
        echo "notarization network failure"
        return 0
      fi
      if tail -n "+$((marker_number + 1))" "$log" | grep -Eqi 'A timestamp was expected but was not found|The timestamp service is not available|unable to communicate with the timestamp service|The timestamp service returned an invalid response' >/dev/null; then
        echo "codesign timestamp service failure"
        return 0
      fi
    fi
    return 1
  fi
  if grep -Eq 'NSURLErrorDomain Code=-(1001|1003|1004|1005|1006|1008|1009|1011)|failed to notarize app.*(timed out|The network connection was lost|Internet connection appears to be offline|Could not connect to the server)' "$log"; then
    echo "notarization network failure"
    return 0
  fi
  if grep -Eqi 'A timestamp was expected but was not found|The timestamp service is not available|unable to communicate with the timestamp service|The timestamp service returned an invalid response' "$log"; then
      echo "codesign timestamp service failure"
      return 0
  fi
  return 1
}

signing_result_status() {
  node -e '
    let input = ""
    process.stdin.on("data", chunk => input += chunk)
    process.stdin.on("end", () => {
      try {
        const result = JSON.parse(input)
        process.stdout.write(`${result.status || ""}\t${result.failureClass || ""}`)
      } catch {
        process.stdout.write("invalid\t")
      }
    })
  '
}

for (( attempt = 1; attempt <= attempts; attempt++ )); do
  log="${log_prefix}-${attempt}.log"
  printf '[macos-build] attempt %d/%d:' "$attempt" "$attempts"
  printf ' %q' "$@"
  printf '\n'

  set +e
  "$@" 2>&1 | tee "$log"
  pipeline_status=("${PIPESTATUS[@]}")
  set -e

  command_status="${pipeline_status[0]:-1}"
  tee_status="${pipeline_status[1]:-1}"

  if [ "$tee_status" -ne 0 ]; then
    echo "::error::[macos-build] attempt $attempt/$attempts failed to write $log (tee exit $tee_status, command exit $command_status)" >&2
    if [ "$command_status" -ne 0 ]; then
      exit "$command_status"
    fi
    exit "$tee_status"
  fi

  if [ "$command_status" -eq 0 ]; then
    echo "[macos-build] attempt $attempt/$attempts succeeded (log: $log)"
    exit 0
  fi

  echo "[macos-build] attempt $attempt/$attempts failed with exit code $command_status (log: $log)" >&2

  if reason="$(transient_reason "$log")"; then
    if [ "$attempt" -ge "$attempts" ]; then
      echo "::error::[macos-build] $reason persisted after $attempts attempts (exit code $command_status, log: $log)" >&2
      exit "$command_status"
    fi
    echo "::warning::[macos-build] $reason on attempt $attempt/$attempts (exit code $command_status); retrying in ${delay}s (log: $log)" >&2
    if [ "$delay" -gt 0 ]; then
      sleep "$delay"
    fi
  else
    echo "::error::[macos-build] non-transient failure on attempt $attempt/$attempts (exit code $command_status); not retrying (log: $log)" >&2
    exit "$command_status"
  fi
done

exit 1
