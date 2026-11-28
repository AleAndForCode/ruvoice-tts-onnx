{ stdenvNoCC }:
let
  pin = path: sha256: builtins.path { inherit path sha256; recursive = false; };
  common = pin ../models/ruvoice-1.1.3-common.tar.gz "c307e1dc9cf2e893bdae2d1d271d749f7bbe669a2a4c358b205398f6a1e8ec4b";
  int8Archive = pin ../models/ruvoice-1.1.3-int8.tar.gz "df90aa4ab8404604c4b8909f1e27563b24c1ddf7162ee02c5e7da25f478d1fa7";
  int8 = stdenvNoCC.mkDerivation {
    pname = "ruvoice-onnx-backbone-int8";
    version = "1.1.3";
    dontUnpack = true;
    dontBuild = true;
    installPhase = ''
      runHook preInstall
      mkdir -p "$out"
      tar -xzf ${int8Archive} -C "$out" backbone.onnx
      runHook postInstall
    '';
  };
in
stdenvNoCC.mkDerivation {
  pname = "ruvoice-onnx-models";
  version = "1.1.3";
  outputs = [ "out" "assets" ];
  dontUnpack = true;
  dontBuild = true;
  installPhase = ''
    runHook preInstall
    mkdir -p "$out" "$assets"
    tar -xzf ${common} -C "$out"
    mv "$out/silero" "$assets/"
    runHook postInstall
  '';
  passthru = { inherit int8; };
}
