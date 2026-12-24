// Tests for web/geo3d/formats.js (Geo3D's file readers). Run: node --test crates/cadastre-server/tests/js/
// KML needs DOMParser, which Node lacks, so it is checked in the browser instead.
const test = require("node:test");
const assert = require("node:assert/strict");
const zlib = require("node:zlib");
const F = require("../../web/geo3d/formats.js");

const near = (a, b, tol, msg) => assert.ok(Math.abs(a - b) <= tol, `${msg}: ${a} vs ${b}`);

test("GeoJSON: collection, bare geometry, legacy crs", () => {
  const fc = F.readGeoJson(JSON.stringify({ type: "FeatureCollection", features: [{ type: "Feature", properties: { a: 1 }, geometry: { type: "Point", coordinates: [8.9, 9.9] } }, { type: "Feature", geometry: null }] }));
  assert.equal(fc.fc.features.length, 1);
  assert.equal(fc.crs, null);
  const g = F.readGeoJson(JSON.stringify({ type: "Polygon", coordinates: [[[0, 0], [1, 0], [1, 1], [0, 0]]] }));
  assert.equal(g.fc.features[0].geometry.type, "Polygon");
  const c = F.readGeoJson(JSON.stringify({ type: "FeatureCollection", crs: { type: "name", properties: { name: "urn:ogc:def:crs:EPSG::32632" } }, features: [] }));
  assert.equal(c.crs, 32632);
  assert.throws(() => F.readGeoJson("{nope"), /Not valid JSON/);
  assert.throws(() => F.readGeoJson('{"a":1}'), /Not GeoJSON/);
});

test("CSV: quoted cells, delimiter, column guess, bad rows skipped", () => {
  const r = F.readCsv('Name;Easting;Northing;Note\n"PB 1";492951,814;1088827,672;"say ""hi"""\nPB2;x;1;\n');
  assert.deepEqual(r.xy, { x: 1, y: 2 });
  assert.equal(r.fc.features.length, 1);
  assert.equal(r.skipped, 1);
  assert.deepEqual(r.fc.features[0].geometry.coordinates, [492951.814, 1088827.672]);
  assert.equal(r.fc.features[0].properties.Note, 'say "hi"');
  assert.throws(() => F.readCsv("a,b\n1,2\n"), /No coordinate columns/);
  assert.equal(F.readCsv("a,b\n1,2\n", { x: 0, y: 1 }).fc.features.length, 1);
});

test("Reprojection: UTM 32N and Minna Mid Belt land in Jos", () => {
  const fc = { type: "FeatureCollection", features: [{ type: "Feature", properties: {}, geometry: { type: "Point", coordinates: [492951.814, 1088827.672] } }] };
  F.reproject(fc, 32632);
  const [lon, lat] = fc.features[0].geometry.coordinates;
  near(lon, 8.935, 0.01, "lon"); near(lat, 9.849, 0.01, "lat");
  assert.ok(F.looksGeographic(fc));
  const t = F.toWgs84(26392);
  const [l2, b2] = t(717000, 650000);
  assert.ok(l2 > 8 && l2 < 10 && b2 > 9 && b2 < 11, `Mid Belt point at ${l2},${b2}`);
  assert.throws(() => F.toWgs84("garbage +proj=nope"), /Unknown coordinate system/);
});

test("PRJ names map to EPSG codes", () => {
  assert.equal(F.crsFromPrj('PROJCS["WGS_1984_UTM_Zone_32N",GEOGCS["GCS_WGS_1984"]]'), 32632);
  assert.equal(F.crsFromPrj('PROJCS["Minna_Nigeria_Mid_Belt",GEOGCS["GCS_Minna"]]'), 26392);
  assert.equal(F.crsFromPrj('PROJCS["Minna / UTM zone 32N",GEOGCS["Minna"]]'), 26332);
  assert.equal(F.crsFromPrj('GEOGCS["GCS_WGS_1984",DATUM["D_WGS_1984"]]'), 4326);
  assert.equal(F.crsFromPrj('PROJCS["x",AUTHORITY["EPSG","26393"]]'), 26393);
});

// ---- a tiny shapefile writer, enough to exercise the reader
function shpPolygons(polys) {
  const recs = polys.map((rings) => {
    const nPts = rings.reduce((s, r) => s + r.length, 0);
    const b = Buffer.alloc(44 + rings.length * 4 + nPts * 16);
    b.writeInt32LE(5, 0);
    b.writeInt32LE(rings.length, 36); b.writeInt32LE(nPts, 40);
    let k = 0, o = 44 + rings.length * 4;
    rings.forEach((r, i) => { b.writeInt32LE(k, 44 + i * 4); k += r.length; for (const [x, y] of r) { b.writeDoubleLE(x, o); b.writeDoubleLE(y, o + 8); o += 16; } });
    return b;
  });
  const head = Buffer.alloc(100); head.writeInt32BE(9994, 0); head.writeInt32LE(1000, 28); head.writeInt32LE(5, 32);
  const parts = [head];
  recs.forEach((r, i) => { const h = Buffer.alloc(8); h.writeInt32BE(i + 1, 0); h.writeInt32BE(r.length / 2, 4); parts.push(h, r); });
  return Buffer.concat(parts);
}
function dbf(fields, rows) {
  const headLen = 32 + fields.length * 32 + 1, recLen = 1 + fields.reduce((s, f) => s + f.len, 0);
  const b = Buffer.alloc(headLen + rows.length * recLen + 1, 0x20);
  b.fill(0, 0, headLen); b[0] = 3; b.writeUInt32LE(rows.length, 4); b.writeUInt16LE(headLen, 8); b.writeUInt16LE(recLen, 10);
  fields.forEach((f, i) => { const p = 32 + i * 32; b.write(f.name, p, "latin1"); b[p + 11] = f.type.charCodeAt(0); b[p + 16] = f.len; });
  b[headLen - 1] = 0x0d;
  rows.forEach((r, i) => { let o = headLen + i * recLen + 1; fields.forEach((f) => { b.write(String(r[f.name]), o, f.len, "utf8"); o += f.len; }); });
  b[b.length - 1] = 0x1a;
  return b;
}
function zip(entries) {
  const locals = [], central = [];
  let off = 0;
  for (const [name, data, deflate] of entries) {
    const body = deflate ? zlib.deflateRawSync(data) : data, nb = Buffer.from(name);
    const lh = Buffer.alloc(30); lh.writeUInt32LE(0x04034b50, 0); lh.writeUInt16LE(deflate ? 8 : 0, 8); lh.writeUInt32LE(body.length, 18); lh.writeUInt32LE(data.length, 22); lh.writeUInt16LE(nb.length, 26);
    const ch = Buffer.alloc(46); ch.writeUInt32LE(0x02014b50, 0); ch.writeUInt16LE(deflate ? 8 : 0, 10); ch.writeUInt32LE(body.length, 20); ch.writeUInt32LE(data.length, 24); ch.writeUInt16LE(nb.length, 28); ch.writeUInt32LE(off, 42);
    locals.push(lh, nb, body); central.push(ch, nb); off += 30 + nb.length + body.length;
  }
  const cd = Buffer.concat(central), end = Buffer.alloc(22);
  end.writeUInt32LE(0x06054b50, 0); end.writeUInt16LE(entries.length, 8); end.writeUInt16LE(entries.length, 10); end.writeUInt32LE(cd.length, 12); end.writeUInt32LE(off, 16);
  return Buffer.concat([...locals, cd, end]);
}

test("Zipped Shapefile: polygons with a hole, attributes, .prj", async () => {
  const outer = [[0, 0], [0, 10], [10, 10], [10, 0], [0, 0]]; // clockwise = outer
  const hole = [[2, 2], [4, 2], [4, 4], [2, 4], [2, 2]]; // counter-clockwise = hole
  const second = [[20, 0], [20, 5], [25, 5], [25, 0], [20, 0]];
  const z = zip([
    ["plots/parcels.shp", shpPolygons([[outer, hole], [outer, second]]), true],
    ["plots/parcels.dbf", dbf([{ name: "UPIN", type: "C", len: 10 }, { name: "AREA", type: "N", len: 8 }], [{ UPIN: "PL1", AREA: 96 }, { UPIN: "PLé", AREA: "" }]), false],
    ["plots/parcels.prj", Buffer.from('PROJCS["WGS_1984_UTM_Zone_32N"]'), false],
    ["plots/parcels.cpg", Buffer.from("UTF-8"), false],
  ]);
  const layers = await F.readFile({ name: "plots.zip", arrayBuffer: async () => z.buffer.slice(z.byteOffset, z.byteOffset + z.length) });
  assert.equal(layers.length, 1);
  const [l] = layers;
  assert.equal(l.name, "parcels"); assert.equal(l.crs, 32632); assert.equal(l.kind, "shapefile");
  assert.equal(l.fc.features.length, 2);
  const [a, b] = l.fc.features;
  assert.equal(a.geometry.type, "Polygon"); assert.equal(a.geometry.coordinates.length, 2);
  assert.deepEqual(a.geometry.coordinates[0][1], [10, 0], "outer ring first, turned counter-clockwise");
  assert.deepEqual(a.geometry.coordinates[1][0], [2, 2], "the hole second");
  assert.deepEqual(a.properties, { UPIN: "PL1", AREA: 96 });
  assert.equal(b.geometry.type, "MultiPolygon"); assert.equal(b.properties.UPIN, "PLé"); assert.equal(b.properties.AREA, null);
});

test("Unsupported files are refused with a reason", async () => {
  await assert.rejects(F.readFile({ name: "a.dwg", text: async () => "" }), /Cannot read \.dwg/);
  await assert.rejects(F.readFile({ name: "a.shp", text: async () => "" }), /Zip the \.shp/);
  await assert.rejects(F.readFile({ name: "a.zip", arrayBuffer: async () => new ArrayBuffer(30) }), /Not a zip/);
});
