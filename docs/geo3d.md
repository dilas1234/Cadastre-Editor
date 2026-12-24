# Geo3D: the GIS workspace

Geo3D is a GIS page beside the editor, at **`/geo3d`**. It is our own build, modelled on the
open-source GeoLibre GIS but sharing none of its code. It lives on the `geo3dlibre` branch until
each milestone is merged.

- Page: `crates/cadastre-server/web/geo3d/` (`geo3d.html`, `geo3d.css`, `geo3d.js`, `formats.js`),
  embedded in the server binary like the rest of `web/`.
- Libraries: the vendored MapLibre GL JS 4.7.1 and proj4 in `web/vendor/`. No CDN, so it works
  without internet access except for the online basemaps.
- Access: any signed-in account (it only reads data, through GET endpoints).

## Milestone 1: 2D workspace (built 25 Dec 2026)

- **Layers panel.** Parcels (`/api/v1/parcels.geojson`, from zoom 12, status choice) and beacons
  (`/api/v1/beacons.geojson`, from zoom 15) load for the current view, up to 5,000 features each.
  For each layer you can show or hide it, change its colour, fill opacity and label field, move it
  up or down, and zoom to it.
- **Add data** (button, or drop files on the map): GeoJSON, CSV/TSV with coordinate columns,
  KML/KMZ, and zipped Shapefiles (`.shp` + `.dbf` + `.prj`, several shapefiles per zip). Files are
  read in the browser and are not sent to the server. A file layer can be saved back as GeoJSON or
  removed.
- **Coordinate systems.** A shapefile's `.prj` and a GeoJSON `crs` member are read. When the
  coordinates are not longitude/latitude and the file doesn't name a system, Geo3D asks for one.
  It offers WGS 84, Web Mercator, UTM 31/32/33N, and Minna (geographic, UTM 31/32N, and the
  West/Mid/East Belts, with EPSG's -92, -93, 122 shift). CSVs always show the dialog so the columns
  can be checked.
- **Identify.** Click the map to see the attributes of every feature under the cursor.
- **Status bar.** Cursor position in longitude/latitude and UTM 32N, and the zoom level.
- **Basemaps.** Esri satellite, OpenStreetMap, or plain (offline). The choice is remembered.

## Tests

- `cargo test -p cadastre-server --test web_assets` checks the page's files are present. It also
  runs the JavaScript tests in `crates/cadastre-server/tests/js/` when Node is installed.
- Run the JavaScript tests directly with `node --test crates/cadastre-server/tests/js/`. They cover
  GeoJSON, CSV, reprojection, `.prj` names, zipped Shapefiles (rings, holes, attributes, encodings)
  and refused files. KML needs a browser and is checked by hand.

## Next

- Milestone 2: 3D terrain and hillshade, extruded parcels, beacons in 3D, globe.
- Milestone 3: saved projects per user, measuring, buffers, export of a selection, and placing
  sheet TIFFs on the map.
