#!/usr/bin/env python3
"""Compare 231 renderings of one native stress frame to NetGlobe's original 4× forward renderer.

Run make xcframework, then python3 scripts/compare-render-images.py output.json on a Metal Mac.
The full reference commit must be present locally. No network access or live capture is needed.
"""
import argparse
import hashlib
import json
import platform
import plistlib
from pathlib import Path
import shlex
import shutil
import subprocess
import tempfile

REFERENCE = "bcec25da9c7d16166ed68c25a0e82eacb44aac26"
RENDER = Path("apps/macos/NetGlobe/Render")
# Only the readback adapter below touches private APIs. Both versions use their production
# update, geometry, shaders, Metal attachments, post-processing and label placement.
ADAPTER = """
extension SURFACE: AuditSurface {
  func prepareAudit(_ frame: TrafficFrame, yaw: Float, zoom: Float, starZoom: Float) throws {
    if let failure { throw AuditError(description: failure) }
    update(frame: frame, selection: nil, hidden: [], focused: nil, search: "", stars: false,
           paused: false, reduced: false, autoRotate: false, alternate: false, reset: 1,
           home: nil, quality: "high", contrast: false, bloom: true, labels: true)
    guard samples == 4, bloomLevels == 2, arcSegments == 64, drawLabels, labelRenderer != nil,
          scene?.globeRouteCount == 5_000, scene?.routes.count == 8_000 else {
      throw AuditError(description: "Expected High quality and 5000 routes plus 3000 links")
    }
    camera.longitude += yaw * .pi / 180
    camera.radius = zoom
    camera.starRadius = starZoom
  }
  func auditPixels(blend: Float, time: Float) throws -> Data {
    guard let device, let command = commandQueue?.makeCommandBuffer() else {
      throw AuditError(description: "Metal command unavailable")
    }
    return try auditReadback(device: device, command: command) { target in
      ENCODE
    }
  }
}
"""
CURRENT_ENCODE = """
      return encode(command: command, target: target, size: auditSize, scale: 2,
                    blend: blend, time: time)
"""
REF_ENCODE = """
      let pass = MTLRenderPassDescriptor()
      pass.colorAttachments[0].texture = target
      pass.colorAttachments[0].loadAction = .clear
      pass.colorAttachments[0].storeAction = .store
      return encode(command: command, pass: pass, size: auditSize, scale: 2,
                    blend: blend, time: time)
"""


def run(*args, **kwargs):
    return subprocess.run(args, check=True, **kwargs)


def git(repo, *args):
    return run("git", "-C", repo, *args, capture_output=True).stdout


def ref(repo, name):
    return git(repo, "show", f"{REFERENCE}:{RENDER}/{name}")


def adapter(surface, encode):
    return ADAPTER.replace("SURFACE", surface).replace("ENCODE", encode)


def original_source(repo, name):
    source = ref(repo, name).decode()
    imports = [line for line in source.splitlines() if line.startswith("import ")]
    body = "\n".join(line for line in source.splitlines() if not line.startswith("import "))
    if name == "GlobeView.swift":
        # Omit only the old SwiftUI adapter, whose Workspace belongs to the previous app.
        begin = body.index("struct GlobeView: NSViewRepresentable")
        end = body.index("@MainActor\nfinal class GlobeSurface", begin)
        body = body[:begin] + body[end:]
        body = body.replace(
            "let library = device.makeDefaultLibrary()",
            'let url = Bundle.main.url(forResource: "reference", withExtension: "metallib"), '
            'let library = try? device.makeLibrary(URL: url)')
        body = body.replace('forResource: "earth-mask"', 'forResource: "reference-earth-mask"')
    source = "\n".join(imports) + "\nextension Original {\n" + body + "\n}\n"
    if name == "GlobeView.swift":
        source += adapter("Original.GlobeSurface", REF_ENCODE)
    return source


def shader(sources, output, work):
    objects = []
    for index, source in enumerate(sources):
        air = work / f"{output.stem}-{index}.air"
        run("xcrun", "--sdk", "macosx", "metal", "-target", "air64-apple-macos14.0",
            f"-fmodules-cache-path={work}/modules", "-fmetal-math-mode=fast",
            "-fmetal-math-fp32-functions=fast", "-c", source, "-o", air)
        objects.append(air)
    run("xcrun", "--sdk", "macosx", "metallib", *objects, "-o", output)


def build(repo, work, driver):
    renderer = Path(shutil.copytree(repo / RENDER, work / "Render"))
    bundle = work / "NetGlobeImageAudit.app"
    contents = bundle / "Contents"
    resources = contents / "Resources"
    resources.mkdir(parents=True)
    binary = contents / "MacOS" / "NetGlobeImageAudit"
    binary.parent.mkdir()
    app = repo / "apps/macos/NetGlobe"
    framework = app.parent / "Vendor/NetGlobeCore.xcframework"
    if not (framework / "Info.plist").is_file():
        raise SystemExit("Build the native engine with make xcframework first.")
    host = platform.machine()
    libraries = plistlib.loads((framework / "Info.plist").read_bytes())["AvailableLibraries"]
    match = next((entry for entry in libraries if entry["SupportedPlatform"] == "macos"
                  and host in entry["SupportedArchitectures"]), None)
    if match is None:
        raise SystemExit(f"No {host} macOS library in {framework}")
    core = framework / match["LibraryIdentifier"]
    # The Rust linker flags accompany this exact archive. A Debug XCFramework has
    # only the builder's architecture; Release also supports the other Mac CPU.
    prefix = f"OTHER_LDFLAGS[arch={host}] = $(inherited)"
    config = (app.parent / "Config/RustLink.xcconfig").read_text().splitlines()
    flags = shlex.split(next(line[len(prefix):] for line in config if line.startswith(prefix)))
    reference_shader = work / "Reference.metal"
    reference_shader.write_bytes(ref(repo, "Globe.metal"))
    (resources / "reference-earth-mask.png").write_bytes(
        git(repo, "show", f"{REFERENCE}:assets/generated/earth-mask.png"))
    shader([reference_shader], resources / "reference.metallib", work)
    shader(sorted(renderer.rglob("*.metal")), resources / "default.metallib", work)

    sources = []
    app_sources = [path for path in app.rglob("*.swift") if (repo / RENDER) not in path.parents]
    for path in sorted(app_sources + list(renderer.rglob("*.swift"))):
        if path == renderer / "GlobeView.swift":
            extended = work / path.name
            extended.write_bytes(path.read_bytes() + adapter("GlobeSurface", CURRENT_ENCODE).encode())
            sources.append(extended)
            continue
        if path.name == "NetGlobeApp.swift":
            # Supply the audit entry point and keep the production app declarations.
            entry = path.read_text()
            assert entry.count("@main\n") == 1
            replaced = work / path.name
            replaced.write_text(entry.replace("@main\n", ""))
            sources.append(replaced)
        else:
            sources.append(path)
    for name in ("GlobeView.swift", "TrafficGeometry.swift", "GlobeLabels.swift",
                 "GlobePostProcessing.swift", "PresentationProbe.swift"):
        wrapped = work / ("Original" + name)
        wrapped.write_text(original_source(repo, name))
        sources.append(wrapped)
    run("xcrun", "swiftc", "-j1", "-O", "-whole-module-optimization", "-D", "DEBUG",
        "-swift-version", "6", "-strict-concurrency=complete", "-target",
        f"{platform.machine()}-apple-macos14.0", "-module-cache-path", work / "modules",
        "-I", core / match["HeadersPath"], *sources, driver, core / match["LibraryPath"],
        *flags, "-o", binary)
    for name in ("earth-mask.png", "cities.json", "timezones.json"):
        shutil.copyfile(repo / "assets/generated" / name, resources / name)
    geo = app / "Resources/GeoFallback"
    if geo.exists():
        shutil.copytree(geo, resources / geo.name)
    (contents / "Info.plist").write_bytes(plistlib.dumps({
        "CFBundleExecutable": binary.name, "CFBundleName": binary.name,
        "CFBundleIdentifier": "io.github.flamingoff.netglobe.image-audit",
        "CFBundlePackageType": "APPL", "CFBundleVersion": "1", "LSBackgroundOnly": True,
        "LSMinimumSystemVersion": "14.0", "NSHighResolutionCapable": True,
    }))
    run("/usr/bin/codesign", "--force", "--sign", "-", bundle)
    hashes = {str(RENDER / path.relative_to(renderer)): hashlib.sha256(path.read_bytes()).hexdigest()
              for path in sorted(renderer.rglob("*")) if path.is_file()}
    return binary, hashes


def main():
    parser = argparse.ArgumentParser(
        description=__doc__, formatter_class=argparse.RawDescriptionHelpFormatter)
    parser.add_argument("--enforce-forward-match", action="store_true",
                        help="also fail on differences from the original forward renderer")
    parser.add_argument("output", type=Path, help="new JSON report path")
    args = parser.parse_args()
    repo = Path(__file__).resolve().parents[1]
    out = args.output.resolve()
    if out.exists():
        parser.error(f"Report exists: {out}")
    out.parent.mkdir(parents=True, exist_ok=True)
    driver = Path(__file__).with_name("RenderImageAudit.swift")
    with tempfile.TemporaryDirectory(prefix="netglobe-image-audit-") as temp:
        work = Path(temp)
        head = git(repo, "rev-parse", "HEAD").decode().strip()
        binary, renderer_hashes = build(repo, work, driver)
        run(binary, work)
        report = json.loads((work / "cases.json").read_text())
        report["reference"] = REFERENCE
        report["candidateHead"] = head
        report["candidateRendererSHA256"] = renderer_hashes
        report["size"] = [1600, 1000]
        report["scale"] = 2
        report["sceneSamples"] = 4
        report["outlierMaxChannelDeltaAbove"] = 2
        report["outlierFractionLimit"] = 0.005
        report["meanAbsoluteErrorLimit"] = 0.5
        report["macOS"] = platform.mac_ver()[0]
        with out.open("x", encoding="utf-8") as destination:
            json.dump(report, destination, indent=2)
            destination.write("\n")
        rows = report["cases"]
        failed = [
            row for row in rows if row["outlierFraction"] > report["outlierFractionLimit"]
            or row["meanAbsoluteError"] > report["meanAbsoluteErrorLimit"]
        ]
        print(f"{len(rows) - len(failed)}/{len(rows)} images within the original forward-renderer tolerances; {out}")
        if len(rows) != 231 or (args.enforce_forward_match and failed):
            raise SystemExit(1)


if __name__ == "__main__":
    main()
