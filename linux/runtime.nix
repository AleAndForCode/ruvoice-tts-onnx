{ stdenv, stdenvNoCC, buildPackages, lib, onnxruntime, fftwFloat, nlohmann_json
, bashNonInteractive, coreutils, models, upstream, frontend, hostFrontend }:
let
  resources = "${upstream}/app/src/main/assets";
  stressDict = buildPackages.stdenvNoCC.mkDerivation {
    pname = "ruvoice-stress-dictionary";
    version = "1.1.3";
    dontUnpack = true;
    dontBuild = true;
    installPhase = ''
      runHook preInstall
      mkdir -p "$out"
      ${hostFrontend}/bin/ruvoice-prepare --compile-stress "${resources}/dicts/stress/Системный.txt" "$out/stress-dict.bin"
      runHook postInstall
    '';
  };
  engine = stdenv.mkDerivation {
    pname = "ruvoice-onnx-engine";
    version = "1.1.3";
    dontUnpack = true;
    buildInputs = [ onnxruntime fftwFloat nlohmann_json ];
    buildPhase = ''
      runHook preBuild
      $CXX -O2 -std=c++17 -Wall -Wextra ${./engine.cpp} -o ruvoice-engine -lonnxruntime -lfftw3f
      runHook postBuild
    '';
    installPhase = ''
      runHook preInstall
      install -Dm755 ruvoice-engine "$out/bin/ruvoice-engine"
      runHook postInstall
    '';
  };
in
stdenvNoCC.mkDerivation {
  pname = "ruvoice-tts";
  version = "1.1.3";
  dontUnpack = true;
  dontBuild = true;
  installPhase = ''
    runHook preInstall
    mkdir -p "$out/bin" "$out/share/ruvoice/silero"
    cp "${resources}/dicts/replace/Системный.txt" "$out/share/ruvoice/replace-system.txt"
    cp ${resources}/{hard_e.txt,morph.bin,emoji_ru.tsv,symbols_ru.tsv} "$out/share/ruvoice/"
    ln -s ${models.assets}/silero/stress.bin "$out/share/ruvoice/silero/stress.bin"
    ln -s ${stressDict}/stress-dict.bin "$out/share/ruvoice/silero/stress-dict.bin"
    install -Dm644 ${upstream}/LICENSE "$out/share/licenses/ruvoice/LICENSE"
    install -Dm644 ${upstream}/README.md "$out/share/licenses/ruvoice/upstream.md"
    install -Dm644 ${resources}/cldr.LICENSE.txt "$out/share/licenses/ruvoice/cldr.LICENSE.txt"
    substitute ${./ruvoice.sh} "$out/bin/ruvoice-tts" \
      --replace-fail '/usr/bin/env bash' "${lib.getExe bashNonInteractive}" \
      --replace-fail '@coreutils@' "${lib.makeBinPath [ coreutils ]}" \
      --replace-fail '@frontend@' "${frontend}/bin/ruvoice-prepare" \
      --replace-fail '@engine@' "${engine}/bin/ruvoice-engine" \
      --replace-fail '@assets@' "$out/share/ruvoice" \
      --replace-fail '@models@' "${models}" \
      --replace-fail '@backbone@' "${models.int8}/backbone.onnx"
    chmod +x "$out/bin/ruvoice-tts"
    runHook postInstall
  '';
  passthru = { inherit engine frontend models; };
  meta = {
    description = "Offline Russian text-to-speech with the RuVoice ONNX models";
    mainProgram = "ruvoice-tts";
    platforms = [ "x86_64-linux" "aarch64-linux" ];
  };
}
