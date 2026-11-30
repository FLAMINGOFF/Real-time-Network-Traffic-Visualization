#!/bin/sh
set -eu
cd "$(dirname "$0")/../.."
base=https://raw.githubusercontent.com/nvkelso/natural-earth-vector/v5.1.2/geojson
mkdir -p build/assets
for layer in ne_110m_land ne_110m_admin_0_boundary_lines_land; do
  curl --fail --location "$base/$layer.geojson" -o "build/assets/$layer.geojson"
done
python3 tools/assetgen/landmask.py build/assets/ne_110m_land.geojson \
  build/assets/ne_110m_admin_0_boundary_lines_land.geojson assets/generated/earth-mask.png
curl --fail --location "$base/ne_110m_populated_places_simple.geojson" -o build/assets/ne_110m_places.geojson
for file in zone.tab zone1970.tab; do
  curl --fail --location "https://raw.githubusercontent.com/eggert/tz/2025b/$file" -o "build/assets/$file"
done
python3 tools/assetgen/locations.py build/assets assets/generated
