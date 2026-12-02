"""Build a native packet-to-screen observer with the production terminal engine, window and Metal path."""
import argparse
import hashlib
import json
from pathlib import Path
import shutil
import subprocess

ROOT = Path(__file__).resolve().parents[2]


def replace(path, old, new):
    original = path.read_text()
    if original.count(old) != 1:
        raise RuntimeError(f"Cannot attach observer to {path.name}")
    path.write_text(original.replace(old, new))


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("build", type=Path, help="new directory")
    parser.add_argument("--components-from", type=Path, default=ROOT,
                        help="checkout containing the prepared XCFramework, Release helper and generated assets")
    parser.add_argument("--native-from", type=Path, help="checkout that built the Rust XCFramework")
    a = parser.parse_args()
    here = a.build.resolve()
    dep = a.components_from.resolve()
    native=(a.native_from or dep).resolve()
    here.mkdir(parents=True, exist_ok=False)
    src = here / "source"
    mac = src / "apps/macos"
    shutil.copytree(ROOT / "apps/macos", mac, ignore=shutil.ignore_patterns("*.xcodeproj", "Vendor"))
    shutil.copytree(native / "apps/macos/Vendor", mac / "Vendor")
    target = mac / "Config/RustLink.xcconfig"
    shutil.copyfile(native / "apps/macos/Config/RustLink.xcconfig", target)
    shutil.copytree(dep / "assets/generated", src / "assets/generated")
    for f in ["NOTICE", "LICENSE"]:
        shutil.copyfile(ROOT / f, src / f)
    helper = src / "build/helper/Release/netglobe-helper"
    helper.parent.mkdir(parents=True)
    shutil.copy2(dep / "build/helper/Release/netglobe-helper", helper)
    spec = mac / "project.yml"
    replace(spec, 'make -C "$SRCROOT/../.." xcframework helper',
            'test -f "$SRCROOT/Vendor/NetGlobeCore.xcframework/Info.plist"')
    app = mac / "NetGlobe"
    shutil.copyfile(Path(__file__).with_name("PacketPresentationWitness.swift"), app / "Render/PacketPresentationWitness.swift")
    native_terminal = native / "apps/macos/NetGlobe/Engine/TerminalCapture.swift"
    shutil.copyfile(native_terminal, app/"Engine/TerminalCapture.swift")
    ws = app / "Stores/Workspace.swift"
    # Keep the normal Workspace poll, view update and drawing lifecycle. Only change the boot source,
    # storage location and the documented visibility preference needed to display local traffic.
    replace(ws, '    activate(initial)', '''
    let capture = try! TerminalCapture()
    try! PacketPresentationWitness.session(capture)
    activate(.terminal(capture))''')
    replace(ws, '        try await client.open(next)', '''
        try await client.open(next, dataDirectory: PacketPresentationWitness.directory.appendingPathComponent("store"))
        var settings = try await client.settings()
        settings.showLan = true
        _ = try await client.saveSettings(settings)''')
    view = app / "Render/GlobeView.swift"
    replace(view, '    pointBuffer = upload(geometry.nodes)', '''    pointBuffer = upload(geometry.nodes)
    let installedAll = geometry.globeRouteCount == frame.routes.count && (geometry.globeRouteCount == 0 || routeBuffer != nil)
    PacketPresentationWitness.installed = installedAll ? .init(sequence: frame.sequence,
      flows: frame.routes.reduce(0) { $0 + $1.flows }, routes: geometry.globeRouteCount,
      rate: frame.routes.reduce(0) { $0 + $1.up + $1.down }) : nil''')
    replace(view, '      let currentProbe = probe', '''      let currentProbe = probe
      let sample = PacketPresentationWitness.installed
      let visible = NSApp.isActive && window?.isKeyWindow == true && window?.occlusionState.contains(.visible) == true
      let matches = sample?.sequence == frameForProbe?.seq && blend == 0''')
    replace(view, '          AppSignposts.didPresent(at: timestamp)', '''          if let sample, matches { PacketPresentationWitness.present(sample, foreground: visible, at: timestamp) }
          AppSignposts.didPresent(at: timestamp)''')
    subprocess.run(["xcodegen", "generate", "--spec", spec], cwd=src, check=True)
    subprocess.run(["xcodebuild", "build", "-project", mac / "NetGlobe.xcodeproj", "-scheme", "NetGlobe",
                    "-configuration", "Release", "-destination", "platform=macOS,arch=arm64", "-jobs", "2",
                    "-derivedDataPath", here / "DerivedData", "ARCHS=arm64", "ONLY_ACTIVE_ARCH=YES",
                    "CODE_SIGN_STYLE=Manual", "CODE_SIGN_IDENTITY=-", "DEVELOPMENT_TEAM=",
                    "ENABLE_HARDENED_RUNTIME=NO", "NG_BUILD_NUMBER=0",
                    "PRODUCT_BUNDLE_IDENTIFIER=io.github.flamingoff.netglobe.acceptance.packet"], check=True)
    binary = here / "DerivedData/Build/Products/Release/NetGlobe.app"
    subprocess.run(["codesign", "--verify", "--strict", binary], check=True)
    archive = next((native / "apps/macos/Vendor/NetGlobeCore.xcframework").rglob("*.a"))
    inputs = [Path("apps/macos/NetGlobe") / f for f in ("Render/GlobeView.swift","Render/PresentationProbe.swift",
              "Render/TrafficGeometry.swift","Stores/Workspace.swift","Engine/EngineClient.swift","Engine/TerminalCapture.swift")]
    provenance = {"guiSourceHead":subprocess.check_output(["git","-C",ROOT,"rev-parse","HEAD"],text=True).strip(),
                  "nativeCheckoutHead":subprocess.check_output(["git","-C",native,"rev-parse","HEAD"],text=True).strip(),
                  "nativeArchiveSHA256":hashlib.sha256(archive.read_bytes()).hexdigest(),
                  "terminalCommandSourceSHA256":hashlib.sha256(native_terminal.read_bytes()).hexdigest(),
                  "originalGUISourceSHA256":{str(f): hashlib.sha256((ROOT/f).read_bytes()).hexdigest() for f in inputs},
                  "observerSourcesSHA256":{f.name:hashlib.sha256(f.read_bytes()).hexdigest() for f in
                      (Path(__file__),Path(__file__).with_name("PacketPresentationWitness.swift"))}}
    (here/"build-provenance.json").write_text(json.dumps(provenance,sort_keys=True,indent=2)+"\n")
    print(binary)


if __name__ == "__main__":
    main()
