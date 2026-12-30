{
  lib,
  stdenv,
  fetchurl,
  autoPatchelfHook,
  darwin,
  makeBinaryWrapper,
  rust-bin,
  unzip,
}:

let
  version = "0.2026.12.27.fb52791";

  # The release links against this exact compiler's librustc_driver.
  rustVersion = "1.100.1";
  rustToolchain = rust-bin.stable.${rustVersion}.minimal;

  # Digests as published on the GitHub release page.
  assets = {
    x86_64-linux = {
      platform = "x86-linux";
      hash = "sha256:5ba9497f2f90cf652b3aced4b5cb259cac6345b69f47c4c704c6a8702e78ac75";
    };
    aarch64-linux = {
      platform = "arm64-linux";
      hash = "sha256:ddbe77ddad5d4b790c0cad567b45a1445baab3bc12335178791467f7e223f7a2";
    };
    aarch64-darwin = {
      platform = "arm64-macos";
      hash = "sha256:9aa31006c93e010339b03eabcee58125ea1e92fdf31816a2d50788462eb720cd";
    };
  };
  asset = assets.${stdenv.hostPlatform.system};
in
stdenv.mkDerivation {
  pname = "verus";
  inherit version;

  src = fetchurl {
    url = "https://github.com/verus-lang/verus/releases/download/release/${version}/verus-${version}-${asset.platform}.zip";
    inherit (asset) hash;
  };

  nativeBuildInputs = [
    makeBinaryWrapper
    unzip
  ]
  ++ lib.optional stdenv.hostPlatform.isLinux autoPatchelfHook
  ++ lib.optional stdenv.hostPlatform.isDarwin darwin.autoSignDarwinBinariesHook;

  buildInputs = [ rustToolchain ] ++ lib.optional stdenv.hostPlatform.isLinux stdenv.cc.cc.lib;

  # Stripping would remove the crate metadata from the bundled vstd libraries.
  dontStrip = true;

  installPhase = ''
    runHook preInstall

    mkdir -p $out/bin $out/lib
    cp -r . $out/lib/verus
    ln -s $out/lib/verus/z3 $out/bin/z3

    for program in verus cargo-verus; do
      makeWrapper $out/lib/verus/$program $out/bin/$program \
        --set VERUS_USE_RUSTUP 0 \
        --set CARGO ${rustToolchain}/bin/cargo \
        --set RUSTC ${rustToolchain}/bin/rustc \
        --prefix PATH : ${rustToolchain}/bin
    done
  ''
  + lib.optionalString stdenv.hostPlatform.isDarwin ''
    install_name_tool -add_rpath ${rustToolchain}/lib $out/lib/verus/rust_verify
  ''
  + ''
    runHook postInstall
  '';

  doInstallCheck = true;
  installCheckPhase = ''
    runHook preInstallCheck

    grep -F '"toolchain": "${rustVersion}-' $out/lib/verus/version.json
    $out/bin/verus --version
    $out/bin/cargo-verus verus --help > /dev/null
    $out/bin/z3 --version

    runHook postInstallCheck
  '';

  passthru = { inherit rustToolchain; };

  meta = {
    description = "Verifier for Rust code, with cargo-verus and the Z3 release it requires";
    homepage = "https://github.com/verus-lang/verus";
    license = lib.licenses.mit;
    mainProgram = "verus";
    platforms = lib.attrNames assets;
    sourceProvenance = [ lib.sourceTypes.binaryNativeCode ];
  };
}
