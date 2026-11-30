"""Build offline city choices and representative time zone locations."""
import hashlib
import json
import re
import sys
from pathlib import Path


def contents(path, expected):
    data = path.read_bytes()
    if hashlib.sha256(data).hexdigest() != expected:
        raise ValueError(f"Unexpected source: {path}")
    return data.decode("utf-8")


def decimal(text, digits):
    d = int(text[1:1 + digits])
    m = int(text[1 + digits:3 + digits])
    s = int(text[3 + digits:] or 0)
    return round((d + m / 60 + s / 3600) * (-1 if text[0] == "-" else 1), 5)


def generate(data, out):
    zones = {}
    for file, fingerprint in [
        ("zone.tab", "586b4207e6c76722de82adcda6bf49d761f668517f45a673f64da83b333eecc4"),
        ("zone1970.tab", "57194e43b001b8f832987b21b82953d997aeeaebeb53a8520140bc12d7d8cfcc"),
    ]:
        for line in contents(data / file, fingerprint).splitlines():
            if not line or line.startswith("#"):
                continue
            countries, coords, zone = line.split("\t")[:3]
            lat, lon = re.fullmatch(r"([+-]\d+)([+-]\d+)", coords).groups()
            zones[zone] = {"country": countries.split(",")[0], "lat": decimal(lat, 2),
                           "lon": decimal(lon, 3), "city": zone.rsplit("/", 1)[-1].replace("_", " ")}
    source = contents(data / "ne_110m_places.geojson",
                      "0dbd25c9ad8bd797ddf164b067f563be5c16be2c002254eb594862377963f9dc")
    cities = []
    for feature in json.loads(source)["features"]:
        p = feature["properties"]
        lon, lat = feature["geometry"]["coordinates"][:2]
        cities.append({"id": str(p["ne_id"]), "name": p["name"], "country": p["iso_a2"],
                       "lat": round(lat, 5), "lon": round(lon, 5)})
    out.mkdir(parents=True, exist_ok=True)
    for name, value in [("timezones", zones), ("cities", sorted(cities, key=lambda c: c["name"]))]:
        (out / (name + ".json")).write_text(json.dumps(value, ensure_ascii=False, sort_keys=True,
           separators=(",", ":")) + "\n", encoding="utf-8", newline="\n")


if __name__ == "__main__":
    generate(Path(sys.argv[1]), Path(sys.argv[2]))
