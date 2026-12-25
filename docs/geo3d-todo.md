# Geo3D to-do list: what we need from the GeoLibre feature list

Source: the GeoLibre feature list (https://geolibre.app/getting-started/), filtered for PLAGIS. We build our own version; none of GeoLibre's code or API is used. Details of what is built: `docs/geo3d.md`.

All of it is our own build at `/geo3d`, on branch `geo3dlibre`. Items are ordered by value to PLAGIS (cadastre, Plateau, offline servers). [x] = built in milestone 1 (commit 6ee94bf).

## 1. Workspace and interface
- [x] Layers panel, map, details panel, status bar, basemap switch, file drop
- [x] Dark layout: menu bar, Layers/Browser rail, layer cards, Style panel, legend, map buttons (commit 6d0015c)
- [ ] Command palette (Ctrl+K): find tools, layers, a UPIN/plot/beacon, and places
- [x] Keyboard shortcuts (N, U, 3, R, Ctrl+O, Del, Esc, ? cheat sheet)
- [ ] Undo/redo for layer and style changes
- [x] Rename layer, drag to reorder, layer info
- [ ] Layer groups (nested, group visibility/opacity), copy/paste a style
- [ ] Right-click menu: copy coordinate (WGS84/UTM 32N/Minna), quick buffer, open in Google Maps
- [x] Status bar: degrees/DMS/UTM/Minna readout cycle, zoom, bearing, pitch, extent, diagnostics
- [ ] Status bar: click to type a coordinate
- [x] Search box: lat/lon, UTM easting/northing, UPIN, beacon number, loaded layers' attributes

## 2. Basemaps and map controls
- [x] Esri satellite, OpenStreetMap, plain offline basemap
- [ ] Offline basemap package (PMTiles of Plateau served by our server) for .11 without internet
- [ ] Controls: fullscreen, geolocate, scale units, coordinate gridlines (UTM grid with edge labels)
- [ ] Measure tool (distance, area, bearing) on the ellipsoid; split-view comparison (two basemaps or two dates)

## 3. 3D (milestone 2)
- [ ] Terrain from our own DEM (COG served by us, or Terrarium tiles), vertical exaggeration, hillshade
- [ ] Parcels extruded by a field; beacons in 3D; tilt/rotate controls and camera reset
- [ ] Globe view (needs MapLibre 5; upgrade from vendored 4.7.1)
- [ ] Elevation under the pointer, elevation profile along a line, line of sight and viewshed
- [ ] 3D Tiles / glTF building models and LiDAR (LAS/LAZ): later, only if PLAGIS has the data

## 4. Adding data
- [x] GeoJSON, CSV (x/y columns), KML/KMZ, zipped Shapefile, with UTM/Minna reprojection
- [ ] GeoTIFF/COG rasters, including scanned charting sheets placed by a georeferencer (ground control points, RMS)
- [ ] GeoPackage, DXF/DWG (survey plans), GPX, Excel; KML folders as layer groups
- [ ] Web services: WMS, WMTS, XYZ, WFS, ArcGIS MapServer/FeatureServer (Aumentum's map service)
- [ ] Server layers beyond parcels/beacons: jobs, history, control points, registry links
- [ ] Coordinate system picker with search (beyond the 11 built-in codes)
- [ ] Large files: vector tiles from the server (`ST_AsMVT`) instead of 5,000-feature GeoJSON

## 5. Styling, labels, legend
- [x] Colour, fill opacity, label field per layer
- [ ] Categorized, graduated (natural breaks, quantile) and rule-based renderers; status-coloured parcels
- [ ] Label options: size, halo, offset, rotation, number formatting; scale-dependent visibility
- [ ] Auto legend on the map; popup designer (choose fields and order per layer)
- [ ] Import/export styles (QGIS QML, SLD) — low priority

## 6. Attributes and selection
- [x] Identify every visible layer at a click
- [ ] Attribute table: filter, sort, select rows to highlight on map, zoom to selection, export CSV/GeoJSON
- [ ] Select by drawing (rectangle, polygon), by expression, by location; quick filters per field
- [ ] Field statistics and simple charts (area by status, parcels by LGA)
- [ ] Edge lengths on selected parcels (corner-to-corner) for checking against survey plans

## 7. Processing
- [ ] Vector tools: buffer, centroid, dissolve, clip, intersect, union, spatial join, check validity/topology
- [ ] Raster tools: hillshade, slope, contours from the DEM
- [ ] Processing history with re-run

## 8. Printing and output
- [ ] Print layout to PDF/PNG: title, legend, scale bar, north arrow, grid in UTM 32N; atlas page per parcel
- [ ] Export map image; export 3D model (glTF) of extruded parcels — later

## 9. Projects and sharing
- [ ] Save/load a project (layers, styles, view) per user on the server: table + `/api/v1/geo3d/projects`
- [ ] Autosave with history; share a read-only link to a project inside PLAGIS; bookmarks of views
- [ ] Startup view and remembered layers

## 10. Field and mobile
- [ ] Responsive layout for tablets/phones; live GPS position and track
- [ ] Field collection form (point + photo) saved to a server layer — only if field teams need it

## Not planned (no PLAGIS use, or out of scope)
- Planetary basemaps, 24 languages, AI assistant, Python/R packages, MCP server, plugin marketplace
- Cesium/Mapbox/ArcGIS engine switching, Earth Engine, STAC/satellite catalogs, live collaboration
- Desktop/App Store/Android store builds, embed postMessage API

## Order of work
- Milestone 2: section 3 (3D) + measure tool. Milestone 3: section 9 (projects) + attribute table + print.
- After that: offline basemap, georeferencer for sheets, styling renderers, processing tools.
