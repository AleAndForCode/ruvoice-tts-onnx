#!/usr/bin/env bash
set -euo pipefail
export LC_ALL=C

usage() {
    cat <<'EOF'
Usage: ./bench.sh [--input FILE|-] [--voice NAME] [--output FILE]
                  [--threads N] [--image IMAGE] [--memory LIMIT]
The default input is stdin and the default output is ruvoice.wav.
EOF
}

input=-
image=ruvoice-onnx:int8
voice=xenia
threads=1
output=ruvoice.wav
memory=
while (($#)); do
    case "$1" in
        --help|-h) usage; exit 0 ;;
        --input|--voice|--image|--threads|--output|--memory)
            if (($# < 2)); then
                echo "$1 requires a value" >&2
                exit 2
            fi
            case "$1" in
                --input) input=$2 ;;
                --voice) voice=$2 ;;
                --image) image=$2 ;;
                --threads) threads=$2 ;;
                --output) output=$2 ;;
                --memory) memory=$2 ;;
            esac
            shift 2 ;;
        *) echo "Unknown option: $1" >&2; usage >&2; exit 2 ;;
    esac
done
if [[ "$input" == - && -t 0 ]]; then
    usage >&2
    exit 2
fi
if [[ ! -d "$(dirname -- "$output")" || -d "$output" ]]; then
    echo "The WAV output must name a file in an existing directory" >&2
    exit 2
fi

work=$(mktemp -d)
container=
cleanup() {
    if [[ -n "$container" ]]; then docker rm -f "$container" >/dev/null 2>&1 || true; fi
    rm -rf -- "$work"
}
trap cleanup EXIT
trap 'exit 130' INT
trap 'exit 143' TERM

if [[ "$input" == - ]]; then
    cat >"$work/input.txt"
else
    if [[ "$input" -ef "$output" ]]; then
        echo "Text input and WAV output must be different files" >&2
        exit 2
    fi
    cp -- "$input" "$work/input.txt"
fi

limits=()
if [[ -n "$memory" ]]; then limits+=(--memory "$memory"); fi

container=$(docker create --pull=never -i --network none --user "$(id -u):$(id -g)" \
    "${limits[@]}" --volume "$work:/out" "$image" \
    --voice "$voice" --threads "$threads" --output /out/result.wav)

kernel_peak=0
sampled_peak=0
peak_file=
cgroup_peak_file() {
    local pid path
    pid=$(docker inspect --format '{{.State.Pid}}' "$container") || return 0
    [[ "$pid" =~ ^[1-9][0-9]*$ && -r "/proc/$pid/cgroup" ]] || return 0
    path=$(awk -F: '$1 == "0" {print $3}' "/proc/$pid/cgroup" 2>/dev/null) || return 0
    if [[ "$path" == *"$container"* && -r "/sys/fs/cgroup$path/memory.peak" ]]; then
        printf '%s\n' "/sys/fs/cgroup$path/memory.peak"
        return
    fi
    path=$(awk -F: '$2 ~ /(^|,)memory(,|$)/ {print $3}' "/proc/$pid/cgroup" 2>/dev/null) || return 0
    if [[ "$path" == *"$container"* && -r "/sys/fs/cgroup/memory$path/memory.max_usage_in_bytes" ]]; then
        printf '%s\n' "/sys/fs/cgroup/memory$path/memory.max_usage_in_bytes"
    fi
}

docker start --attach --interactive "$container" <"$work/input.txt" &
attached=$!
while kill -0 "$attached" 2>/dev/null; do
    if [[ -z "$peak_file" ]]; then peak_file=$(cgroup_peak_file); fi
    if [[ -n "$peak_file" ]]; then
        if { read -r value <"$peak_file"; } 2>/dev/null && [[ "$value" =~ ^[0-9]+$ ]]; then
            if ((value > kernel_peak)); then kernel_peak=$value; fi
        fi
    else
        sleep 0.1
        peak_file=$(cgroup_peak_file)
        if [[ -z "$peak_file" ]]; then
            value=$(docker stats --no-stream --format '{{.MemUsage}}' "$container" 2>/dev/null |
                awk '{
                    n = $1
                    if (n ~ /GiB$/) n *= 1073741824
                    else if (n ~ /MiB$/) n *= 1048576
                    else if (n ~ /KiB$/) n *= 1024
                    printf "%.0f\n", n
                }') || value=
            if [[ "$value" =~ ^[0-9]+$ ]] && ((value > sampled_peak)); then sampled_peak=$value; fi
        fi
    fi
    sleep 0.1
done

attach_status=0
wait "$attached" || attach_status=$?
read -r status oom started finished < <(docker inspect --format \
    '{{.State.ExitCode}} {{.State.OOMKilled}} {{.State.StartedAt}} {{.State.FinishedAt}}' "$container")
if ((status == 0)); then status=$attach_status; fi

if ((kernel_peak > 0)); then
    awk -v n="$kernel_peak" 'BEGIN {printf "Container memory: %.2f MiB (kernel peak observed)\n", n/1048576}'
elif ((sampled_peak > 0)); then
    awk -v n="$sampled_peak" 'BEGIN {printf "Container memory: %.2f MiB (sampled Docker working-set peak)\n", n/1048576}'
else
    echo "Container memory: unavailable"
fi
if ((status != 0)); then
    if [[ "$oom" == true ]]; then echo "Docker reports an OOM kill" >&2; fi
    exit "$status"
fi

start_ns=$(date -d "$started" +%s%N)
finish_ns=$(date -d "$finished" +%s%N)
bytes=$(stat -c %s -- "$work/result.wav")
mv -fT -- "$work/result.wav" "$output"
awk -v ns="$((finish_ns - start_ns))" -v bytes="$bytes" -v image="$image" -v voice="$voice" -v threads="$threads" '
    BEGIN {
        wall = ns / 1e9
        audio = (bytes - 44) / 96000
        printf "Image: %s | Voice: %s | Threads: %s\n", image, voice, threads
        printf "Wall time: %.2f s | Audio: %.2f s | Real-time factor: %.3f\n", wall, audio, wall / audio
    }'
