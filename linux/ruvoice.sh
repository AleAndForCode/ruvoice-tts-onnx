#!/usr/bin/env bash
set -euo pipefail
export PATH="@coreutils@:${PATH:-}"

usage() {
    cat <<'EOF'
Usage: ruvoice-tts --output FILE [--voice NAME] [--threads N] < article.txt
       ruvoice-tts --output-raw [--voice NAME] [--threads N] < article.txt
       ruvoice-tts --list-voices
Reads UTF-8 Russian text from stdin. Writes 48 kHz signed 16-bit mono audio.
--output-raw streams little-endian PCM to stdout.
EOF
}

output_conflict() {
    echo 'Choose one of --output FILE or --output-raw' >&2
    exit 2
}

voice=xenia
threads=1
output=
format=
while (($#)); do
    case "$1" in
        --help|-h) usage; exit 0 ;;
        --list-voices) exec @frontend@ @assets@ --list-voices ;;
        --output-raw)
            [[ "$format" != wav ]] || output_conflict
            format=raw
            shift
            ;;
        --voice|--threads|--output)
            if (($# < 2)); then
                echo "$1 requires a value" >&2
                exit 2
            fi
            case "$1" in
                --voice) voice=$2 ;;
                --threads) threads=$2 ;;
                --output)
                    [[ "$format" != raw && "$2" != --output-raw ]] || output_conflict
                    format=wav
                    output=$2
                    ;;
            esac
            shift 2 ;;
        *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done
if [[ -z "$format" || ( "$format" == wav && -z "$output" ) || ! "$threads" =~ ^[1-9][0-9]?$ ]]; then
    usage >&2
    exit 2
fi
plan=$(mktemp)
trap 'rm -f -- "$plan"' EXIT
@frontend@ @assets@ "$voice" @engine@ @models@ "$threads" >"$plan"
if [[ "$format" == raw ]]; then
    @engine@ synth-raw @models@ @backbone@ "$threads" <"$plan"
else
    @engine@ synth @models@ @backbone@ "$threads" "$output" <"$plan"
fi
