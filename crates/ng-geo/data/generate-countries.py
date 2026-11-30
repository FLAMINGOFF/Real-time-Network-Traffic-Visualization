"""Generate offline country label points from Natural Earth v5.1.2 (public domain).

Source: https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson/ne_10m_admin_0_countries.geojson
License: https://www.naturalearthdata.com/about/terms-of-use/
Usage: python generate-countries.py <downloaded-geojson> <countries.json>
"""
import hashlib
import json
import sys
from pathlib import Path

source = Path(sys.argv[1]).read_bytes()
if hashlib.sha256(source).hexdigest() != "239eec57ac17f100a11e2536cffc56752c318b50ae765b0918ff7aab4ce8f255":
    raise ValueError("Unexpected Natural Earth source")
countries = {}
features = sorted(json.loads(source)["features"], key=lambda f: -f["properties"]["POP_EST"])
for feature in features:
    place = feature["properties"]
    iso = place["ISO_A2_EH"]
    if len(iso) != 2 or not iso.isupper():
        continue
    if iso in countries:
        # Several small dependencies share the ISO code of the principal territory.
        continue
    countries[iso] = {
        "en": place["NAME_EN"], "zh": place["NAME_ZH"],
        "lat": place["LABEL_Y"], "lon": place["LABEL_X"],
    }
Path(sys.argv[2]).write_text(json.dumps(countries, ensure_ascii=False, sort_keys=True,
    separators=(",", ":")) + "\n", encoding="utf-8", newline="\n")
