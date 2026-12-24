// Geo3D file readers: turn a dropped or chosen file into GeoJSON in the browser, with nothing sent to
// the server. GeoJSON, CSV/TSV with coordinate columns, KML/KMZ and zipped Shapefiles. Coordinates
// are reprojected to WGS84 with proj4 when the file is in another CRS.
// Pure functions (no DOM except DOMParser for KML), so they run under Node for the tests too.
(function (root) {
  "use strict";

  // Coordinate systems Plateau data arrives in (same table as the editor's Catalog). Minna → WGS84
  // uses EPSG's (-92, -93, 122) shift.
  const MINNA = "+ellps=clrk80 +towgs84=-92,-93,122,0,0,0,0 +units=m +no_defs";
  const CRS = {
    4326: { name: "WGS 84 (longitude/latitude)", def: "+proj=longlat +datum=WGS84 +no_defs" },
    3857: { name: "Web Mercator", def: "+proj=merc +a=6378137 +b=6378137 +lat_ts=0 +lon_0=0 +x_0=0 +y_0=0 +k=1 +units=m +nadgrids=@null +no_defs" },
    32631: { name: "WGS 84 / UTM 31N", def: "+proj=utm +zone=31 +datum=WGS84 +units=m +no_defs" },
    32632: { name: "WGS 84 / UTM 32N (fabric)", def: "+proj=utm +zone=32 +datum=WGS84 +units=m +no_defs" },
    32633: { name: "WGS 84 / UTM 33N", def: "+proj=utm +zone=33 +datum=WGS84 +units=m +no_defs" },
    4263: { name: "Minna (longitude/latitude)", def: "+proj=longlat +ellps=clrk80 +towgs84=-92,-93,122,0,0,0,0 +no_defs" },
    26331: { name: "Minna / UTM 31N", def: `+proj=utm +zone=31 ${MINNA}` },
    26332: { name: "Minna / UTM 32N", def: `+proj=utm +zone=32 ${MINNA}` },
    26391: { name: "Minna / Nigeria West Belt", def: `+proj=tmerc +lat_0=4 +lon_0=4.5 +k=0.99975 +x_0=230738.26 +y_0=0 ${MINNA}` },
    26392: { name: "Minna / Nigeria Mid Belt", def: `+proj=tmerc +lat_0=4 +lon_0=8.5 +k=0.99975 +x_0=670553.98 +y_0=0 ${MINNA}` },
    26393: { name: "Minna / Nigeria East Belt", def: `+proj=tmerc +lat_0=4 +lon_0=12.5 +k=0.99975 +x_0=1110369.7 +y_0=0 ${MINNA}` },
  };

  function proj() {
    const p = root.proj4 || (typeof require === "function" ? require("../vendor/proj4.js") : null);
    if (!p) throw new Error("proj4 is not loaded");
    return p;
  }

  // A proj4 definition for an EPSG code, a proj string or WKT; null when unknown.
  function crsDef(crs) {
    if (crs == null || crs === "") return null;
    if (typeof crs === "number" || /^\d+$/.test(String(crs))) return CRS[Number(crs)] ? CRS[Number(crs)].def : null;
    const m = /^EPSG:(\d+)$/i.exec(String(crs).trim());
    if (m) return CRS[Number(m[1])] ? CRS[Number(m[1])].def : null;
    return String(crs);
  }

  // A function (x, y) → [lon, lat]; identity for WGS84. Throws on a CRS proj4 cannot read.
  function toWgs84(crs) {
    const def = crsDef(crs);
    if (!def || def === CRS[4326].def) return (x, y) => [x, y];
    let t;
    try { t = proj()(def, CRS[4326].def); } catch (e) { throw new Error("Unknown coordinate system: " + String(crs).slice(0, 80)); }
    return (x, y) => t.forward([x, y]);
  }

  // Guess the EPSG code from a .prj's WKT for the systems in the table; else the WKT itself.
  function crsFromPrj(wkt) {
    const w = String(wkt || "").trim();
    if (!w) return null;
    const auth = /AUTHORITY\["EPSG",\s*"?(\d+)"?\]\s*\]\s*$/i.exec(w);
    if (auth && CRS[Number(auth[1])]) return Number(auth[1]);
    const name = (/^(?:PROJCS|GEOGCS)\["([^"]+)"/i.exec(w) || [])[1] || "";
    const n = name.toLowerCase().replace(/[^a-z0-9]+/g, " ").trim();
    const zone = /utm zone (\d+) ?n/.exec(n);
    if (zone && /wgs 1984|wgs 84/.test(n) && CRS[32600 + Number(zone[1])]) return 32600 + Number(zone[1]);
    if (zone && /minna/.test(n) && CRS[26300 + Number(zone[1])]) return 26300 + Number(zone[1]);
    if (/minna.*west belt/.test(n)) return 26391;
    if (/minna.*mid belt/.test(n)) return 26392;
    if (/minna.*east belt/.test(n)) return 26393;
    if (/^gcs wgs 1984$|^wgs 84$/.test(n)) return 4326;
    if (/^gcs minna$|^minna$/.test(n)) return 4263;
    if (/web mercator|pseudo mercator/.test(n)) return 3857;
    return w; // proj4 reads many WKT strings directly
  }

  // Apply fn to every position of a geometry (in place).
  function mapCoords(geom, fn) {
    if (!geom) return geom;
    const walk = (c) => (typeof c[0] === "number" ? fn(c) : c.map(walk));
    if (geom.type === "GeometryCollection") geom.geometries.forEach((g) => mapCoords(g, fn));
    else geom.coordinates = walk(geom.coordinates);
    return geom;
  }

  function reproject(fc, crs) {
    const t = toWgs84(crs);
    for (const f of fc.features) mapCoords(f.geometry, (c) => { const [x, y] = t(c[0], c[1]); return c.length > 2 ? [x, y, c[2]] : [x, y]; });
    return fc;
  }

  // Whether coordinates look like longitude/latitude (to warn when a projected file has no CRS).
  function looksGeographic(fc) {
    let ok = true, any = false;
    for (const f of fc.features) {
      mapCoords(JSON.parse(JSON.stringify(f.geometry)), (c) => { any = true; if (Math.abs(c[0]) > 180 || Math.abs(c[1]) > 90) ok = false; return c; });
      if (!ok) break;
    }
    return any && ok;
  }

  function bbox(fc) {
    const b = [Infinity, Infinity, -Infinity, -Infinity];
    for (const f of fc.features) mapCoords(JSON.parse(JSON.stringify(f.geometry || null)), (c) => {
      b[0] = Math.min(b[0], c[0]); b[1] = Math.min(b[1], c[1]); b[2] = Math.max(b[2], c[0]); b[3] = Math.max(b[3], c[1]); return c;
    });
    return b[0] === Infinity ? null : b;
  }

  // ---------------------------------------------------------------------------------- GeoJSON
  function readGeoJson(text) {
    let g;
    try { g = JSON.parse(text); } catch (e) { throw new Error("Not valid JSON: " + e.message); }
    let fc;
    if (g.type === "FeatureCollection") fc = g;
    else if (g.type === "Feature") fc = { type: "FeatureCollection", features: [g] };
    else if (g.type && g.coordinates !== undefined || g.type === "GeometryCollection") fc = { type: "FeatureCollection", features: [{ type: "Feature", properties: {}, geometry: g }] };
    else throw new Error("Not GeoJSON: no FeatureCollection, Feature or geometry");
    fc.features = (fc.features || []).filter((f) => f && f.geometry).map((f) => ({ type: "Feature", properties: f.properties || {}, geometry: f.geometry }));
    // A legacy "crs" member (EPSG or OGC URN) names the file's CRS.
    const name = g.crs && g.crs.properties && g.crs.properties.name;
    const m = name && /EPSG(?:::|:)(\d+)/i.exec(name);
    return { fc, crs: m && Number(m[1]) !== 4326 ? Number(m[1]) : null };
  }

  // ---------------------------------------------------------------------------------- CSV
  function parseDelimited(text) {
    const first = text.split(/\r?\n/, 1)[0];
    const counts = [",", ";", "\t", "|"].map((d) => [d, first.split(d).length]);
    const delim = counts.sort((a, b) => b[1] - a[1])[0][0];
    const rows = [];
    let row = [], cell = "", q = false;
    for (let i = 0; i < text.length; i++) {
      const ch = text[i];
      if (q) {
        if (ch === '"' && text[i + 1] === '"') { cell += '"'; i++; }
        else if (ch === '"') q = false;
        else cell += ch;
      } else if (ch === '"' && cell === "") q = true;
      else if (ch === delim) { row.push(cell); cell = ""; }
      else if (ch === "\n" || ch === "\r") {
        if (ch === "\r" && text[i + 1] === "\n") i++;
        row.push(cell); cell = "";
        if (row.length > 1 || row[0] !== "") rows.push(row);
        row = [];
      } else cell += ch;
    }
    row.push(cell);
    if (row.length > 1 || row[0] !== "") rows.push(row);
    return rows;
  }

  const X_NAMES = ["x", "lon", "long", "lng", "longitude", "easting", "east", "e", "point_x"];
  const Y_NAMES = ["y", "lat", "latitude", "northing", "north", "n", "point_y"];

  // The x and y column indices (by name, case-insensitive), or null.
  function guessXY(header) {
    const low = header.map((h) => h.trim().toLowerCase());
    const find = (names) => { for (const n of names) { const i = low.indexOf(n); if (i >= 0) return i; } return -1; };
    const x = find(X_NAMES), y = find(Y_NAMES);
    return x >= 0 && y >= 0 ? { x, y } : null;
  }

  // CSV → points. opts.x / opts.y are column indices (default: guessed).
  function readCsv(text, opts = {}) {
    const rows = parseDelimited(text.replace(/^\uFEFF/, ""));
    if (rows.length < 2) throw new Error("The file has no data rows");
    const header = rows[0].map((h, i) => h.trim() || "column" + (i + 1));
    const xy = opts.x != null && opts.y != null ? { x: opts.x, y: opts.y } : guessXY(header);
    if (!xy) { const e = new Error("No coordinate columns found (looked for x/y, lon/lat, easting/northing)"); e.header = header; throw e; }
    const features = [];
    let skipped = 0;
    for (const r of rows.slice(1)) {
      const x = parseFloat(String(r[xy.x] || "").replace(/,/g, ".")), y = parseFloat(String(r[xy.y] || "").replace(/,/g, "."));
      if (!isFinite(x) || !isFinite(y)) { skipped++; continue; }
      const props = {};
      header.forEach((h, i) => { const v = r[i]; props[h] = v !== undefined && v !== "" && !isNaN(Number(v)) && i !== xy.x && i !== xy.y ? Number(v) : v ?? null; });
      features.push({ type: "Feature", properties: props, geometry: { type: "Point", coordinates: [x, y] } });
    }
    return { fc: { type: "FeatureCollection", features }, crs: null, header, xy, skipped };
  }

  // ---------------------------------------------------------------------------------- KML
  function readKml(text) {
    const Parser = root.DOMParser;
    if (!Parser) throw new Error("KML needs a browser (DOMParser)");
    const doc = new Parser().parseFromString(text, "application/xml");
    if (doc.getElementsByTagName("parsererror").length) throw new Error("Not valid KML (XML error)");
    const kids = (el, name) => Array.from(el.childNodes).filter((n) => n.nodeType === 1 && n.localName === name);
    const all = (el, name) => Array.from(el.getElementsByTagNameNS("*", name));
    const coords = (el) => {
      const c = all(el, "coordinates")[0];
      return c ? c.textContent.trim().split(/\s+/).map((t) => t.split(",").map(Number)).filter((p) => p.length >= 2 && isFinite(p[0]) && isFinite(p[1])).map((p) => [p[0], p[1]]) : [];
    };
    const geom = (el) => {
      switch (el.localName) {
        case "Point": { const c = coords(el); return c.length ? { type: "Point", coordinates: c[0] } : null; }
        case "LineString": return { type: "LineString", coordinates: coords(el) };
        case "LinearRing": return { type: "LineString", coordinates: coords(el) };
        case "Polygon": {
          const outer = kids(el, "outerBoundaryIs").flatMap((b) => all(b, "LinearRing")).map(coords);
          const inner = kids(el, "innerBoundaryIs").flatMap((b) => all(b, "LinearRing")).map(coords);
          return outer.length ? { type: "Polygon", coordinates: [outer[0], ...inner] } : null;
        }
        case "MultiGeometry": {
          const gs = Array.from(el.childNodes).filter((n) => n.nodeType === 1).map(geom).filter(Boolean);
          return gs.length === 1 ? gs[0] : { type: "GeometryCollection", geometries: gs };
        }
        default: return null;
      }
    };
    const features = [];
    for (const pm of all(doc, "Placemark")) {
      const g = Array.from(pm.childNodes).filter((n) => n.nodeType === 1).map(geom).find(Boolean);
      if (!g) continue;
      const props = {};
      const name = kids(pm, "name")[0], desc = kids(pm, "description")[0];
      if (name) props.name = name.textContent.trim();
      if (desc) props.description = desc.textContent.trim();
      for (const d of all(pm, "Data")) props[d.getAttribute("name")] = (all(d, "value")[0] || { textContent: "" }).textContent.trim();
      for (const d of all(pm, "SimpleData")) props[d.getAttribute("name")] = d.textContent.trim();
      features.push({ type: "Feature", properties: props, geometry: g });
    }
    return { fc: { type: "FeatureCollection", features }, crs: null };
  }

  // ---------------------------------------------------------------------------------- ZIP
  // Read a zip's entries: { name → Uint8Array }. Stored and deflated entries (DecompressionStream).
  async function unzip(buf) {
    const u8 = new Uint8Array(buf), dv = new DataView(u8.buffer, u8.byteOffset, u8.byteLength);
    let eocd = -1;
    for (let i = u8.length - 22; i >= Math.max(0, u8.length - 65557); i--) if (dv.getUint32(i, true) === 0x06054b50) { eocd = i; break; }
    if (eocd < 0) throw new Error("Not a zip file");
    const count = dv.getUint16(eocd + 10, true);
    let p = dv.getUint32(eocd + 16, true);
    const out = {};
    for (let n = 0; n < count; n++) {
      if (dv.getUint32(p, true) !== 0x02014b50) throw new Error("Damaged zip directory");
      const method = dv.getUint16(p + 10, true), size = dv.getUint32(p + 20, true);
      const nameLen = dv.getUint16(p + 28, true), extraLen = dv.getUint16(p + 30, true), commentLen = dv.getUint16(p + 32, true);
      const local = dv.getUint32(p + 42, true);
      const name = new TextDecoder().decode(u8.subarray(p + 46, p + 46 + nameLen));
      p += 46 + nameLen + extraLen + commentLen;
      if (name.endsWith("/")) continue;
      const start = local + 30 + dv.getUint16(local + 26, true) + dv.getUint16(local + 28, true);
      const raw = u8.subarray(start, start + size);
      if (method === 0) out[name] = raw;
      else if (method === 8) out[name] = new Uint8Array(await new Response(new Blob([raw]).stream().pipeThrough(new DecompressionStream("deflate-raw"))).arrayBuffer());
      else throw new Error(`Zip entry ${name} uses an unsupported compression (${method})`);
    }
    return out;
  }

  // ---------------------------------------------------------------------------------- Shapefile
  function signedArea(ring) {
    let a = 0;
    for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) a += (ring[i][0] - ring[j][0]) * (ring[i][1] + ring[j][1]); // edge j → i
    return a / 2; // > 0: clockwise (shapefile outer ring)
  }
  function pointInRing(pt, ring) {
    let inside = false;
    for (let i = 0, j = ring.length - 1; i < ring.length; j = i++) {
      const [xi, yi] = ring[i], [xj, yj] = ring[j];
      if (yi > pt[1] !== yj > pt[1] && pt[0] < ((xj - xi) * (pt[1] - yi)) / (yj - yi) + xi) inside = !inside;
    }
    return inside;
  }

  // Shapefile rings → Polygon / MultiPolygon: clockwise rings are outers, each hole goes to the outer containing it.
  function ringsToPolygon(rings) {
    const outers = [], holes = [];
    for (const r of rings) (signedArea(r) >= 0 ? outers : holes).push(r);
    if (!outers.length) return { type: "Polygon", coordinates: holes.map((h) => h.slice().reverse()) };
    const polys = outers.map((o) => [o.slice().reverse()]); // GeoJSON outers are counter-clockwise
    for (const h of holes) {
      const k = outers.findIndex((o) => pointInRing(h[0], o));
      polys[k >= 0 ? k : 0].push(h.slice().reverse());
    }
    return polys.length === 1 ? { type: "Polygon", coordinates: polys[0] } : { type: "MultiPolygon", coordinates: polys };
  }

  function readShp(buf) {
    const dv = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
    if (dv.getInt32(0, false) !== 9994) throw new Error("Not a .shp file");
    const geoms = [];
    let p = 100;
    while (p + 8 <= buf.byteLength) {
      const len = dv.getInt32(p + 4, false) * 2;
      const r = p + 8;
      p = r + len;
      if (len < 4) { geoms.push(null); continue; }
      const type = dv.getInt32(r, true);
      const base = type % 10; // 1 point, 3 polyline, 5 polygon, 8 multipoint (Z = +10, M = +20)
      if (type === 0) { geoms.push(null); continue; }
      if (base === 1) { geoms.push({ type: "Point", coordinates: [dv.getFloat64(r + 4, true), dv.getFloat64(r + 12, true)] }); continue; }
      if (base === 8) {
        const n = dv.getInt32(r + 36, true), pts = [];
        for (let i = 0; i < n; i++) pts.push([dv.getFloat64(r + 40 + i * 16, true), dv.getFloat64(r + 48 + i * 16, true)]);
        geoms.push({ type: "MultiPoint", coordinates: pts });
        continue;
      }
      if (base === 3 || base === 5) {
        const nParts = dv.getInt32(r + 36, true), nPts = dv.getInt32(r + 40, true);
        const parts = [];
        for (let i = 0; i < nParts; i++) parts.push(dv.getInt32(r + 44 + i * 4, true));
        const pts0 = r + 44 + nParts * 4;
        const rings = parts.map((s, i) => {
          const e = i + 1 < nParts ? parts[i + 1] : nPts, ring = [];
          for (let k = s; k < e; k++) ring.push([dv.getFloat64(pts0 + k * 16, true), dv.getFloat64(pts0 + k * 16 + 8, true)]);
          return ring;
        });
        if (base === 3) geoms.push(rings.length === 1 ? { type: "LineString", coordinates: rings[0] } : { type: "MultiLineString", coordinates: rings });
        else geoms.push(ringsToPolygon(rings));
        continue;
      }
      throw new Error("Unsupported shape type " + type);
    }
    return geoms;
  }

  function readDbf(buf, encoding) {
    const dv = new DataView(buf.buffer, buf.byteOffset, buf.byteLength);
    const n = dv.getUint32(4, true), headLen = dv.getUint16(8, true), recLen = dv.getUint16(10, true);
    let dec;
    try { dec = new TextDecoder(encoding || "utf-8"); } catch { dec = new TextDecoder("utf-8"); }
    const ascii = new TextDecoder("latin1");
    const fields = [];
    for (let p = 32; p < headLen - 1 && buf[p] !== 0x0d; p += 32) {
      fields.push({ name: ascii.decode(buf.subarray(p, p + 11)).replace(/\0.*$/, "").trim(), type: String.fromCharCode(buf[p + 11]), len: buf[p + 16] });
    }
    const rows = [];
    for (let i = 0; i < n; i++) {
      const r = headLen + i * recLen;
      if (r + recLen > buf.byteLength) break;
      const row = {};
      let o = r + 1; // deletion flag
      for (const f of fields) {
        const s = dec.decode(buf.subarray(o, o + f.len)).trim();
        o += f.len;
        if (f.type === "N" || f.type === "F") row[f.name] = s === "" || isNaN(Number(s)) ? null : Number(s);
        else if (f.type === "L") row[f.name] = /^[YyTt]$/.test(s) ? true : /^[NnFf]$/.test(s) ? false : null;
        else if (f.type === "D") row[f.name] = /^\d{8}$/.test(s) ? `${s.slice(0, 4)}-${s.slice(4, 6)}-${s.slice(6, 8)}` : s || null;
        else row[f.name] = s;
      }
      rows.push(row);
    }
    return rows;
  }

  const CPG = { "1252": "windows-1252", "65001": "utf-8", "ansi 1252": "windows-1252", "utf8": "utf-8", "utf-8": "utf-8", "iso-8859-1": "iso-8859-1" };

  // Every shapefile in a zip → one layer each: [{ name, fc, crs }].
  async function readShapefileZip(buf) {
    const files = await unzip(buf);
    const byBase = {};
    for (const [name, data] of Object.entries(files)) {
      const m = /^(.*)\.(shp|dbf|prj|cpg)$/i.exec(name);
      if (m && !/__MACOSX\//.test(name)) (byBase[m[1]] = byBase[m[1]] || {})[m[2].toLowerCase()] = data;
    }
    const layers = [];
    for (const [base, f] of Object.entries(byBase)) {
      if (!f.shp) continue;
      const geoms = readShp(f.shp);
      const cpg = f.cpg ? new TextDecoder().decode(f.cpg).trim().toLowerCase() : "";
      const rows = f.dbf ? readDbf(f.dbf, CPG[cpg] || cpg || "utf-8") : [];
      const features = geoms.map((g, i) => (g ? { type: "Feature", properties: rows[i] || {}, geometry: g } : null)).filter(Boolean);
      const crs = f.prj ? crsFromPrj(new TextDecoder().decode(f.prj)) : null;
      layers.push({ name: base.split("/").pop(), fc: { type: "FeatureCollection", features }, crs: crs === 4326 ? null : crs });
    }
    if (!layers.length) throw new Error("No .shp file in the zip");
    return layers;
  }

  // ---------------------------------------------------------------------------------- Entry
  // Read a File/Blob-like { name, text(), arrayBuffer() } → [{ name, fc, crs, kind }].
  // crs is what the file says (null = WGS84 or unknown); the caller reprojects.
  async function readFile(file, opts = {}) {
    const name = file.name || "data";
    const ext = (/\.([^.]+)$/.exec(name) || [])[1]?.toLowerCase() || "";
    const base = name.replace(/\.[^.]+$/, "");
    if (ext === "geojson" || ext === "json") { const r = readGeoJson(await file.text()); return [{ name: base, ...r, kind: "geojson" }]; }
    if (ext === "csv" || ext === "tsv" || ext === "txt") { const r = readCsv(await file.text(), opts); return [{ name: base, ...r, kind: "csv" }]; }
    if (ext === "kml") { const r = readKml(await file.text()); return [{ name: base, ...r, kind: "kml" }]; }
    if (ext === "kmz") {
      const files = await unzip(await file.arrayBuffer());
      const kml = Object.keys(files).find((k) => /\.kml$/i.test(k));
      if (!kml) throw new Error("No .kml inside the .kmz");
      return [{ name: base, ...readKml(new TextDecoder().decode(files[kml])), kind: "kml" }];
    }
    if (ext === "zip") return (await readShapefileZip(await file.arrayBuffer())).map((l) => ({ ...l, kind: "shapefile" }));
    if (ext === "shp") throw new Error("Zip the .shp with its .dbf, .shx and .prj, then add the .zip");
    throw new Error(`Cannot read .${ext || "?"} files. Use GeoJSON, CSV, KML/KMZ or a zipped Shapefile.`);
  }

  const api = { CRS, crsDef, toWgs84, crsFromPrj, mapCoords, reproject, looksGeographic, bbox, readGeoJson, parseDelimited, guessXY, readCsv, readKml, unzip, readShp, readDbf, ringsToPolygon, readShapefileZip, readFile };
  if (typeof module === "object" && module.exports) module.exports = api;
  else root.Geo3dFormats = api;
})(typeof window !== "undefined" ? window : globalThis);
