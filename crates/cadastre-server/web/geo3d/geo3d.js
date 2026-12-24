// Geo3D: a GIS workspace beside the editor. Milestone 1 is the 2D workspace: a layer list (the
// fabric's parcels and beacons from the server, plus files added in the browser), basemaps, simple
// styling, identify and a coordinate status bar. Added files never leave the browser.
"use strict";

const $ = (id) => document.getElementById(id);
const F = window.Geo3dFormats;
const PLATEAU = [[8.2, 8.3], [10.7, 10.5]];
const UTM = "+proj=utm +zone=32 +datum=WGS84 +units=m +no_defs";
const FONT = ["OpenSans-Regular"];
const PALETTE = ["#1f77b4", "#e6550d", "#2ca02c", "#9467bd", "#d62728", "#17becf", "#bcbd22", "#8c564b", "#e377c2"];
const IS_POLY = ["match", ["geometry-type"], ["Polygon", "MultiPolygon"], true, false];
const IS_LINE = ["match", ["geometry-type"], ["LineString", "MultiLineString"], true, false];
const IS_POINT = ["match", ["geometry-type"], ["Point", "MultiPoint"], true, false];
const empty = () => ({ type: "FeatureCollection", features: [] });

function h(tag, attrs, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k === "class") e.className = v;
    else if (k in e && k !== "list") e[k] = v;
    else e.setAttribute(k, v);
  }
  e.append(...kids.flat().filter((x) => x != null && x !== false));
  return e;
}

function say(text, bad) {
  const m = $("stMsg");
  m.textContent = text || ""; m.classList.toggle("bad", !!bad);
  clearTimeout(say.t);
  if (text) say.t = setTimeout(() => { m.textContent = ""; }, bad ? 12000 : 6000);
}
function busy(text) { const b = $("busy"); b.textContent = text || ""; b.hidden = !text; }

async function getJson(url, signal) {
  const r = await fetch(url, { signal });
  if (r.status === 401) { location.assign("/login"); throw new Error("Sign in first."); }
  if (!r.ok) throw new Error((await r.json().catch(() => ({}))).message || `The server answered ${r.status}`);
  return r.json();
}

/* ===================================================================================== Map */
const BASEMAPS = {
  imagery: { tiles: ["https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}"], maxzoom: 18, attribution: "Imagery © Esri" },
  osm: { tiles: ["https://tile.openstreetmap.org/{z}/{x}/{y}.png"], maxzoom: 19, attribution: "© OpenStreetMap contributors" },
};
const savedBase = localStorage.getItem("geo3d.basemap");
const base0 = savedBase in BASEMAPS || savedBase === "plain" ? savedBase : "imagery";
const map = new maplibregl.Map({
  container: "map",
  style: {
    version: 8,
    glyphs: "/editor/vendor/fonts/{fontstack}/{range}.pbf",
    sources: Object.fromEntries(Object.entries(BASEMAPS).map(([k, b]) => [k, { type: "raster", tileSize: 256, ...b }])),
    layers: [
      { id: "background", type: "background", paint: { "background-color": "#eef0ea" } },
      ...Object.keys(BASEMAPS).map((k) => ({ id: "base-" + k, type: "raster", source: k, layout: { visibility: k === base0 ? "visible" : "none" } })),
    ],
  },
  bounds: PLATEAU,
  attributionControl: { compact: true },
});
map.addControl(new maplibregl.NavigationControl({ visualizePitch: true }), "top-right");
map.addControl(new maplibregl.ScaleControl({ unit: "metric" }), "bottom-left");

function setBasemap(key) {
  for (const k of Object.keys(BASEMAPS)) map.setLayoutProperty("base-" + k, "visibility", k === key ? "visible" : "none");
  localStorage.setItem("geo3d.basemap", key);
}
$("basemap").value = base0;
$("basemap").addEventListener("change", (e) => setBasemap(e.target.value));
$("homeBtn").addEventListener("click", () => map.fitBounds(PLATEAU, { padding: 20 }));

/* ===================================================================================== Layers
 * layers[0] is drawn on top. Each layer has a GeoJSON source and up to four map layers:
 * fill + outline for polygons, line, circle for points, and a label. */
const layers = [];
let seq = 0, colorSeq = 0;

const SERVER = {
  parcels: {
    name: "Parcels", url: "/api/v1/parcels.geojson", minzoom: 12, limit: 5000, color: "#b22222", geom: "polygon",
    fields: ["parcel_number", "property_number", "status", "area", "parcel_area", "job_id"], label: "property_number",
    statuses: ["posted", "draft", "submitted", "historic", "archived", "all"],
  },
  beacons: {
    name: "Beacons", url: "/api/v1/beacons.geojson", minzoom: 15, limit: 5000, color: "#111111", geom: "point",
    fields: ["number", "is_control", "easting", "northing"], label: "number",
  },
};

function addLayer(spec) {
  const id = "L" + ++seq;
  const l = {
    id, name: spec.name, kind: spec.kind, geom: spec.geom || "mixed", color: spec.color || PALETTE[colorSeq++ % PALETTE.length],
    opacity: spec.opacity ?? 0.35, visible: true, label: spec.label || "", fields: spec.fields || [], open: false,
    server: spec.server || null, status: spec.status || "posted", data: spec.data || empty(), count: null, note: "",
  };
  map.addSource(id, { type: "geojson", data: l.data });
  const poly = l.geom === "polygon" || l.geom === "mixed", line = l.geom === "line" || l.geom === "mixed", point = l.geom === "point" || l.geom === "mixed";
  if (poly) {
    map.addLayer({ id: id + "-fill", type: "fill", source: id, filter: IS_POLY, paint: { "fill-color": l.color, "fill-opacity": l.opacity } });
    map.addLayer({ id: id + "-outline", type: "line", source: id, filter: IS_POLY, paint: { "line-color": l.color, "line-width": 1.2 } });
  }
  if (line) map.addLayer({ id: id + "-line", type: "line", source: id, filter: IS_LINE, paint: { "line-color": l.color, "line-width": 2 } });
  if (point) map.addLayer({ id: id + "-circle", type: "circle", source: id, filter: IS_POINT, paint: { "circle-color": l.color, "circle-radius": 4, "circle-stroke-color": "#fff", "circle-stroke-width": 1 } });
  map.addLayer({ id: id + "-label", type: "symbol", source: id, layout: {
    visibility: l.label ? "visible" : "none", "text-field": ["to-string", ["get", l.label || "_"]], "text-font": FONT, "text-size": 11,
    "text-variable-anchor": ["center", "top", "bottom"], "text-radial-offset": 0.6, "symbol-placement": "point",
  }, paint: { "text-color": "#111", "text-halo-color": "#fff", "text-halo-width": 1.4 } });
  layers.unshift(l);
  restack();
  renderLayers();
  return l;
}

const subLayers = (l) => ["-fill", "-outline", "-line", "-circle", "-label"].map((s) => l.id + s).filter((x) => map.getLayer(x));
// Labels of every layer sit above all shapes; shapes stack in list order.
function restack() {
  for (const l of [...layers].reverse()) for (const s of subLayers(l)) if (!s.endsWith("-label")) map.moveLayer(s);
  for (const l of [...layers].reverse()) map.moveLayer(l.id + "-label");
}

function styleLayer(l) {
  const vis = l.visible ? "visible" : "none";
  for (const s of subLayers(l)) map.setLayoutProperty(s, "visibility", s.endsWith("-label") ? (l.visible && l.label ? "visible" : "none") : vis);
  if (map.getLayer(l.id + "-fill")) { map.setPaintProperty(l.id + "-fill", "fill-color", l.color); map.setPaintProperty(l.id + "-fill", "fill-opacity", l.opacity); }
  if (map.getLayer(l.id + "-outline")) map.setPaintProperty(l.id + "-outline", "line-color", l.color);
  if (map.getLayer(l.id + "-line")) map.setPaintProperty(l.id + "-line", "line-color", l.color);
  if (map.getLayer(l.id + "-circle")) map.setPaintProperty(l.id + "-circle", "circle-color", l.color);
  if (l.label) map.setLayoutProperty(l.id + "-label", "text-field", ["to-string", ["get", l.label]]);
}

function removeLayer(l) {
  for (const s of subLayers(l)) map.removeLayer(s);
  map.removeSource(l.id);
  layers.splice(layers.indexOf(l), 1);
  renderLayers();
}

function moveLayer(l, by) {
  const i = layers.indexOf(l), j = i + by;
  if (j < 0 || j >= layers.length) return;
  layers.splice(i, 1); layers.splice(j, 0, l);
  restack(); renderLayers();
}

function zoomTo(l) {
  if (l.server) { map.fitBounds(PLATEAU, { padding: 20 }); return; }
  const b = F.bbox(l.data);
  if (!b) { say("This layer has no features to zoom to."); return; }
  if (b[0] === b[2] && b[1] === b[3]) map.flyTo({ center: [b[0], b[1]], zoom: 17 });
  else map.fitBounds([[b[0], b[1]], [b[2], b[3]]], { padding: 40, maxZoom: 18 });
}

function fieldsOf(fc) {
  const set = new Set();
  for (const f of fc.features.slice(0, 500)) for (const k of Object.keys(f.properties || {})) set.add(k);
  return [...set];
}

function renderLayers() {
  const ul = $("layers");
  ul.replaceChildren(...layers.map((l, i) => {
    const swatch = h("span", { class: "swatch" + (l.geom === "point" ? " point" : ""), style: `background:${l.color}` });
    const count = l.count == null ? "" : l.count.toLocaleString();
    const row = h("div", { class: "lrow" },
      h("input", { type: "checkbox", checked: l.visible, title: "Show or hide", "aria-label": "Show " + l.name, onchange: (e) => { l.visible = e.target.checked; styleLayer(l); if (l.visible && l.server) refreshServer(l); } }),
      swatch,
      h("span", { class: "lname", title: l.name, onclick: () => { l.open = !l.open; renderLayers(); } }, l.name, count ? h("small", {}, count) : null),
      h("button", { type: "button", class: "icon", title: "Zoom to layer", "aria-label": "Zoom to " + l.name, onclick: () => zoomTo(l) }, "⌖"),
      h("button", { type: "button", class: "icon", title: l.open ? "Less" : "Style and options", "aria-expanded": String(l.open), onclick: () => { l.open = !l.open; renderLayers(); } }, l.open ? "▴" : "▾"));
    const kids = [row];
    if (l.open) {
      const label = h("select", { onchange: (e) => { l.label = e.target.value; styleLayer(l); } },
        h("option", { value: "" }, "None"), ...l.fields.map((f) => h("option", { value: f, selected: f === l.label }, f)));
      const more = h("div", { class: "lmore" },
        h("span", {}, "Colour"), h("input", { type: "color", value: l.color, oninput: (e) => { l.color = e.target.value; swatch.style.background = l.color; styleLayer(l); } }),
        l.geom !== "point" && l.geom !== "line" ? [h("span", {}, "Fill"), h("input", { type: "range", min: 0, max: 1, step: 0.05, value: l.opacity, oninput: (e) => { l.opacity = Number(e.target.value); styleLayer(l); } })] : null,
        h("span", {}, "Label"), label,
        l.server && l.server.statuses ? [h("span", {}, "Status"), h("select", { onchange: (e) => { l.status = e.target.value; refreshServer(l, true); } },
          ...l.server.statuses.map((s) => h("option", { value: s, selected: s === l.status }, s)))] : null,
        l.note ? h("span", { class: "lnote" }, l.note) : null,
        h("div", { class: "lacts" },
          h("button", { type: "button", class: "btn", disabled: i === 0, onclick: () => moveLayer(l, -1) }, "Up"),
          h("button", { type: "button", class: "btn", disabled: i === layers.length - 1, onclick: () => moveLayer(l, 1) }, "Down"),
          !l.server ? h("button", { type: "button", class: "btn", onclick: () => download(l) }, "Save GeoJSON") : null,
          !l.server ? h("button", { type: "button", class: "btn danger", onclick: () => removeLayer(l) }, "Remove") : null));
      kids.push(more);
    } else if (l.note) kids.push(h("div", { class: "lmore" }, h("span", { class: "lnote" }, l.note)));
    return h("li", { class: "layer" }, ...kids);
  }));
  $("layerCount").textContent = layers.length ? `${layers.length}` : "";
}

function download(l) {
  const blob = new Blob([JSON.stringify(l.data)], { type: "application/geo+json" });
  const a = h("a", { href: URL.createObjectURL(blob), download: l.name.replace(/[^\w.-]+/g, "_") + ".geojson" });
  document.body.append(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

/* ===================================================================================== Server layers */
async function refreshServer(l, force) {
  if (!l.server || !l.visible) return;
  const s = l.server;
  if (map.getZoom() < s.minzoom) {
    l.note = `Zoom in to see ${s.name.toLowerCase()}.`;
    if (l.count !== null) { l.count = null; map.getSource(l.id).setData(empty()); }
    renderLayers(); return;
  }
  const b = map.getBounds();
  const bbox = [b.getWest(), b.getSouth(), b.getEast(), b.getNorth()].map((v) => v.toFixed(6)).join(",");
  const key = `${bbox}|${l.status}`;
  if (!force && key === l.lastKey) return;
  l.lastKey = key;
  if (l.abort) l.abort.abort();
  l.abort = new AbortController();
  const params = new URLSearchParams({ bbox, limit: String(s.limit) });
  if (s.statuses) params.set("status", l.status);
  try {
    const fc = await getJson(`${s.url}?${params}`, l.abort.signal);
    l.data = fc; l.count = fc.features.length;
    l.note = l.count >= s.limit ? `Showing the first ${s.limit.toLocaleString()}; zoom in for the rest.` : "";
    map.getSource(l.id).setData(fc);
  } catch (e) {
    if (e.name === "AbortError") return;
    l.lastKey = null;
    l.note = "Could not load: " + e.message;
  }
  renderLayers();
}

let refreshTimer = 0;
map.on("moveend", () => {
  clearTimeout(refreshTimer);
  refreshTimer = setTimeout(() => layers.forEach((l) => refreshServer(l)), 150);
});

/* ===================================================================================== Adding files */
function crsOptions(sel, chosen) {
  sel.replaceChildren(...Object.entries(F.CRS).map(([code, c]) => h("option", { value: code, selected: String(code) === String(chosen) }, `EPSG:${code} — ${c.name}`)));
  if (chosen && !F.CRS[chosen]) sel.prepend(h("option", { value: "file", selected: true }, "As the file's .prj says"));
}

// Ask for the coordinate system (and the x/y columns of a CSV). Resolves to { crs, x, y } or null.
function askCrs(item, why) {
  const d = $("crsDialog");
  $("crsTitle").textContent = `Add “${item.name}”`;
  $("crsText").textContent = why;
  const csv = item.kind === "csv";
  $("xyPick").hidden = !csv;
  if (csv) {
    for (const [id, idx] of [["xCol", item.xy ? item.xy.x : 0], ["yCol", item.xy ? item.xy.y : 1]])
      $(id).replaceChildren(...item.header.map((c, i) => h("option", { value: i, selected: i === idx }, c)));
  }
  crsOptions($("crsSel"), item.crs || (csv && item.fc.features.length && !F.looksGeographic(item.fc) ? 32632 : 4326));
  return new Promise((resolve) => {
    d.onclose = () => {
      if (d.returnValue !== "ok") return resolve(null);
      const v = $("crsSel").value;
      resolve({ crs: v === "file" ? item.crs : Number(v), x: Number($("xCol").value), y: Number($("yCol").value) });
    };
    d.returnValue = "";
    d.showModal();
  });
}

function geomKind(fc) {
  const kinds = new Set(fc.features.map((f) => (f.geometry.type.replace("Multi", "") === "Polygon" ? "polygon" : f.geometry.type.replace("Multi", "") === "LineString" ? "line" : f.geometry.type.replace("Multi", "") === "Point" ? "point" : "mixed")));
  return kinds.size === 1 ? [...kinds][0] : "mixed";
}

async function addFile(file) {
  busy(`Reading ${file.name}…`);
  let items;
  try { items = await F.readFile(file); }
  catch (e) {
    if (e.header) items = [{ name: file.name.replace(/\.[^.]+$/, ""), kind: "csv", header: e.header, xy: null, fc: empty(), crs: null, needXY: true }];
    else { busy(); say(`${file.name}: ${e.message}`, true); return; }
  }
  busy();
  for (const item of items) {
    let crs = item.crs;
    // Ask when a CSV needs columns, or the coordinates are clearly not longitude/latitude and the file names no CRS.
    const projected = item.fc.features.length && !F.looksGeographic(item.fc);
    if (item.kind === "csv" || (projected && !crs)) {
      const why = item.needXY ? "Choose the columns that hold the coordinates." : projected ? "These coordinates are not longitude/latitude. Which system are they in?" : "Check the coordinate columns and system.";
      const a = await askCrs(item, why);
      if (!a) continue;
      if (item.kind === "csv" && (item.needXY || a.x !== item.xy?.x || a.y !== item.xy?.y)) {
        try { Object.assign(item, F.readCsv(await file.text(), { x: a.x, y: a.y })); } catch (e) { say(`${file.name}: ${e.message}`, true); continue; }
      }
      crs = a.crs;
    }
    try { if (crs && crs !== 4326) F.reproject(item.fc, crs); }
    catch (e) { say(`${item.name}: ${e.message}`, true); continue; }
    if (!item.fc.features.length) { say(`${item.name}: no features with a location.`, true); continue; }
    if (!F.looksGeographic(item.fc)) { say(`${item.name}: the coordinates are still not longitude/latitude. Check the coordinate system.`, true); continue; }
    const l = addLayer({ name: item.name, kind: item.kind, data: item.fc, geom: geomKind(item.fc), fields: fieldsOf(item.fc) });
    l.count = item.fc.features.length;
    if (item.skipped) l.note = `${item.skipped} rows had no usable coordinates.`;
    renderLayers();
    zoomTo(l);
    say(`Added ${item.name}: ${l.count.toLocaleString()} features.`);
  }
}

async function addFiles(list) { for (const f of list) await addFile(f); }

$("addData").addEventListener("click", () => $("fileInput").click());
$("fileInput").addEventListener("change", async (e) => { await addFiles([...e.target.files]); e.target.value = ""; });
const wrap = document.querySelector(".mapwrap");
let dragDepth = 0;
wrap.addEventListener("dragenter", (e) => { if (e.dataTransfer.types.includes("Files")) { dragDepth++; $("drop").hidden = false; e.preventDefault(); } });
wrap.addEventListener("dragover", (e) => { if (e.dataTransfer.types.includes("Files")) e.preventDefault(); });
wrap.addEventListener("dragleave", () => { if (--dragDepth <= 0) { dragDepth = 0; $("drop").hidden = true; } });
wrap.addEventListener("drop", (e) => { e.preventDefault(); dragDepth = 0; $("drop").hidden = true; addFiles([...e.dataTransfer.files]); });

/* ===================================================================================== Identify */
function showIdentify(hits) {
  const body = $("identifyBody");
  if (!hits.length) { $("identify").hidden = true; return; }
  body.replaceChildren(...hits.slice(0, 20).map(({ layer, f }) => {
    const props = Object.entries(f.properties || {}).filter(([k]) => !k.startsWith("_"));
    return h("div", { class: "feat" }, h("h4", {}, layer.name),
      h("table", {}, h("tbody", {}, ...(props.length ? props : [["(no attributes)", ""]]).map(([k, v]) => h("tr", {}, h("td", {}, k), h("td", {}, v == null ? "" : String(v)))))));
  }));
  if (hits.length > 20) body.append(h("p", { class: "muted" }, `…and ${hits.length - 20} more.`));
  $("identify").hidden = false;
  map.resize();
}
$("closeIdentify").addEventListener("click", () => { $("identify").hidden = true; map.resize(); });

map.on("click", (e) => {
  const pad = 4, box = [[e.point.x - pad, e.point.y - pad], [e.point.x + pad, e.point.y + pad]];
  const ids = layers.filter((l) => l.visible).flatMap((l) => subLayers(l).filter((s) => !s.endsWith("-label")));
  const seen = new Set(), hits = [];
  for (const f of map.queryRenderedFeatures(box, { layers: ids })) {
    const layer = layers.find((l) => l.id === f.source);
    const key = f.source + ":" + (f.id ?? JSON.stringify(f.properties));
    if (layer && !seen.has(key)) { seen.add(key); hits.push({ layer, f }); }
  }
  hits.sort((a, b) => layers.indexOf(a.layer) - layers.indexOf(b.layer));
  showIdentify(hits);
});

/* ===================================================================================== Status bar */
const toUtm = proj4("WGS84", UTM);
map.on("mousemove", (e) => {
  const { lng, lat } = e.lngLat;
  $("stLonLat").textContent = `Lon ${lng.toFixed(6)}  Lat ${lat.toFixed(6)}`;
  const [x, y] = toUtm.forward([lng, lat]);
  $("stUtm").textContent = `UTM 32N  E ${x.toFixed(2)}  N ${y.toFixed(2)}`;
});
const showZoom = () => { $("stZoom").textContent = `Zoom ${map.getZoom().toFixed(1)}`; };
map.on("zoom", showZoom);

/* ===================================================================================== Start */
map.once("style.load", () => {
  showZoom();
  for (const key of ["parcels", "beacons"]) {
    const s = SERVER[key];
    const l = addLayer({ name: s.name, kind: "server", server: s, geom: s.geom, color: s.color, opacity: key === "parcels" ? 0.08 : 1, fields: s.fields });
    refreshServer(l);
  }
});
fetch("/api/v1/me").then((r) => (r.ok ? r.json() : null)).then((me) => { if (me) $("me").textContent = me.username || me.subject || ""; }).catch(() => {});
