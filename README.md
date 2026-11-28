# RuVoice TTS ONNX

Offline Russian text-to-speech for Linux. RuVoice TTS ONNX pairs a Rust text frontend with CPU inference in ONNX Runtime and an INT8 vocoder backbone. It includes 22 Russian voices and runs on x86_64 and ARM64 Linux.

## Quick start

```sh
printf '%s\n' 'Привет, мир!' |
  docker run --rm -i --network none --user "$(id -u):$(id -g)" \
    -v "$PWD:/out" ghcr.io/aleandforcode/ruvoice-tts-onnx:v1.1.3 --output /out/hello.wav
```

```sh
printf '%s\n' 'Привет, мир!' |
  nix run git+https://github.com/AleAndForCode/ruvoice-tts-onnx.git -- --output hello.wav
```

Use Nix 2.27 or newer with flakes enabled. The model archives are stored in Git LFS and checked against pinned SHA-256 hashes. To work from a local checkout, install Git LFS and pull the model files. [Nix Git LFS support](https://nix.dev/manual/nix/2.27/release-notes/rl-2.27)

```sh
git clone https://github.com/AleAndForCode/ruvoice-tts-onnx.git
cd ruvoice-tts-onnx
git lfs install --local
git lfs pull
nix build path:.
./result/bin/ruvoice-tts --list-voices
```

The CLI reads UTF-8 text from stdin. It defaults to the `xenia` voice and one inference thread. Use `--voice NAME` and `--threads N` to override them. `--output FILE` writes a 48 kHz mono WAV to a file in a writable directory.

Use `--output-raw` for headerless 48 kHz signed 16-bit little-endian mono PCM on stdout. For example, pipe it into FFmpeg to encode Opus in an Ogg container.

```bash
set -o pipefail
./result/bin/ruvoice-tts --output-raw --voice xenia < article.txt |
  ffmpeg -f s16le -ar 48000 -ac 1 -i pipe:0 -c:a libopus -b:a 32k article.ogg
```

## Docker

`ruvoice-tts-docker` builds a layered image containing the default package and its runtime dependencies for the selected Linux system. To cross-build for an ARM64 device on x86_64, use the second command and load the archive on the target.

```sh
nix build 'git+https://github.com/AleAndForCode/ruvoice-tts-onnx.git#ruvoice-tts-docker' -o result-image
nix build 'git+https://github.com/AleAndForCode/ruvoice-tts-onnx.git#pkgsCross.aarch64-multiplatform.ruvoice-tts-docker' -o result-arm64-image
```

Load the archive matching the Docker host. The example below loads the ARM64 image and writes a WAV into the current directory.

```sh
docker load < result-arm64-image
printf '%s\n' 'Привет, мир!' |
  docker run --rm -i --network none --user "$(id -u):$(id -g)" \
    -v "$PWD:/out" ruvoice-onnx:int8 --output /out/hello.wav
```

## Use as a flake input

Add RuVoice as a flake input.

```nix
inputs.ruvoice.url = "git+https://github.com/AleAndForCode/ruvoice-tts-onnx.git";
```

For a native or emulated build, add the package to your image's `contents` so callers can launch `ruvoice-tts` from its `bin` directory.

```nix
contents = [ inputs.ruvoice.packages.${system}.default ];
```

For a cross-build, add the overlay to your cross-configured Nixpkgs import and use `pkgs.ruvoice-tts` in the image's `contents`. This example selects the RuVoice flake's pinned Nixpkgs. [Nixpkgs cross-compilation reference](https://nixos.org/manual/nixpkgs/stable/#chap-cross)

```nix
pkgs = import inputs.ruvoice.inputs.nixpkgs {
  localSystem = "x86_64-linux";
  crossSystem = { config = "aarch64-unknown-linux-gnu"; };
  overlays = [ inputs.ruvoice.overlays.default ];
};
```

The package includes the models and dictionaries. Synthesis needs a writable temporary directory at `${TMPDIR:-/tmp}`. To cross-build just the binary package, use `#pkgsCross.aarch64-multiplatform.default` in the flake reference.

## Orange Pi Zero 2

This port was built to synthesize Russian articles on a memory-constrained Orange Pi Zero 2. Two runs on the board used the INT8 image with Xenia and one thread. Real-time factor is wall time divided by audio duration. Memory is the observed kernel cgroup peak for each run.

| Audio | Wall time | Real-time factor | Peak container memory |
|---:|---:|---:|---:|
| 38.56 s | 46.06 s | 1.194 | 158.47 MiB |
| 61.66 s | 70.98 s | 1.151 | 170.53 MiB |

After loading the image, run the benchmark from a checkout with your own UTF-8 text.

```sh
./bench.sh --input article.txt --voice xenia --threads 1 --output article.wav
```

## Models and license

The ONNX model bundle was converted from the assets of upstream RuVoice TTS 1.1.3, including the Silero `v5_5_ru` voice model. See the upstream attribution for Silero Stress, CLDR, and the other bundled resources. [RuVoice TTS 1.1.3](https://github.com/kost-t-human/ruvoice-tts/releases/tag/v1.1.3) · [Upstream licenses and credits](https://github.com/kost-t-human/ruvoice-tts/blob/6ae704fc52c029f444a29bd78ee1b59b9e92bbf0/README.md#лицензии-и-благодарности)

RuVoice TTS ONNX and the voice model are distributed under CC BY-NC-SA 4.0. The license permits noncommercial use and requires attribution and share-alike licensing for distributed adaptations. [LICENSE](LICENSE)
