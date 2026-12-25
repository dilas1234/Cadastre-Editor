// Geo3D: a GIS workspace beside the editor. Dark workspace with a menu bar, a Layers/Browser panel
// on the left, a Style panel on the right, map controls, a legend, and a status bar.
// Data: the fabric's parcels and beacons from the server for the current view, plus files added in
// the browser (they never leave it). Milestone 1 of docs/geo3d-todo.md.
"use strict";

const $ = (id) => document.getElementById(id);
const F = window.Geo3dFormats;
const PLATEAU = [[8.2, 8.3], [10.7, 10.5]];
const FONT = ["OpenSans-Regular"];
const PALETTE = ["#3b82f6", "#f97316", "#22c55e", "#a855f7", "#ef4444", "#06b6d4", "#eab308", "#ec4899", "#84cc16"];
const IS_POLY = ["match", ["geometry-type"], ["Polygon", "MultiPolygon"], true, false];
const IS_LINE = ["match", ["geometry-type"], ["LineString", "MultiLineString"], true, false];
const IS_POINT = ["match", ["geometry-type"], ["Point", "MultiPoint"], true, false];
const empty = () => ({ type: "FeatureCollection", features: [] });
const store = { get: (k, d) => { try { const v = localStorage.getItem("geo3d." + k); return v == null ? d : JSON.parse(v); } catch { return d; } }, set: (k, v) => localStorage.setItem("geo3d." + k, JSON.stringify(v)) };

/* ===================================================================================== Icons */
const ICONS = {
  folder: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v8a2 2 0 0 1-2 2H5a2 2 0 0 1-2-2z"/>',
  layers: '<path d="m12 3 9 5-9 5-9-5z"/><path d="m3 13 9 5 9-5"/>',
  stack: '<path d="m12 3 9 5-9 5-9-5z"/><path d="m3 12 9 5 9-5"/><path d="m3 16 9 5 9-5"/>',
  plus: '<path d="M12 5v14M5 12h14"/>',
  eye: '<path d="M2 12s3.5-7 10-7 10 7 10 7-3.5 7-10 7S2 12 2 12z"/><circle cx="12" cy="12" r="3"/>',
  eyeOff: '<path d="M3 3l18 18"/><path d="M10.6 5.1A10 10 0 0 1 12 5c6.5 0 10 7 10 7a17 17 0 0 1-3.2 4.2M6.6 6.6C3.8 8.4 2 12 2 12s3.5 7 10 7a9.7 9.7 0 0 0 5.4-1.6"/><path d="M9.9 9.9a3 3 0 0 0 4.2 4.2"/>',
  panelLeft: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M9 4v16"/>',
  panelRight: '<rect x="3" y="4" width="18" height="16" rx="2"/><path d="M15 4v16"/>',
  search: '<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5"/>',
  cube: '<path d="M12 2 3 7v10l9 5 9-5V7z"/><path d="M3 7l9 5 9-5M12 12v10"/>',
  map: '<path d="M9 4 3 6v14l6-2 6 2 6-2V4l-6 2z"/><path d="M9 4v14M15 6v14"/>',
  fullscreen: '<path d="M4 9V4h5M20 9V4h-5M4 15v5h5M20 15v5h-5"/>',
  compass: '<path d="M12 3l4 9h-8z" fill="#ef4444" stroke="#ef4444"/><path d="M12 21l-4-9h8z"/>',
  chevron: '<path d="m6 9 6 6 6-6"/>',
  x: '<path d="M6 6l12 12M18 6 6 18"/>',
  upload: '<path d="M12 16V4m0 0-4 4m4-4 4 4M4 20h16"/>',
  sliders: '<path d="M4 6h10M18 6h2M4 12h4M12 12h8M4 18h12"/><circle cx="16" cy="6" r="2"/><circle cx="10" cy="12" r="2"/><circle cx="18" cy="18" r="2"/>',
  bug: '<rect x="8" y="6" width="8" height="13" rx="4"/><path d="M12 10v9M4 13h4M16 13h4M5 7l3 2M19 7l-3 2M5 19l3-2M19 19l-3-2"/>',
  grip: '<g fill="currentColor" stroke="none"><circle cx="9" cy="6" r="1.4"/><circle cx="15" cy="6" r="1.4"/><circle cx="9" cy="12" r="1.4"/><circle cx="15" cy="12" r="1.4"/><circle cx="9" cy="18" r="1.4"/><circle cx="15" cy="18" r="1.4"/></g>',
  up: '<path d="m6 15 6-6 6 6"/>',
  down: '<path d="m6 9 6 6 6-6"/>',
  zoomTo: '<circle cx="11" cy="11" r="7"/><path d="m20 20-3.5-3.5M11 8v6M8 11h6"/>',
  more: '<g fill="currentColor" stroke="none"><circle cx="5" cy="12" r="1.7"/><circle cx="12" cy="12" r="1.7"/><circle cx="19" cy="12" r="1.7"/></g>',
  info: '<circle cx="12" cy="12" r="9"/><path d="M12 11v6M12 7.5v.5"/>',
  trash: '<path d="M4 7h16M10 11v6M14 11v6M6 7l1 13h10l1-13M9 7V4h6v3"/>',
  project: '<path d="M3 7a2 2 0 0 1 2-2h4l2 2h8a2 2 0 0 1 2 2v1H3z"/><path d="M3 10h18l-2 9H5z"/>',
  edit: '<path d="M4 20h4L19 9l-4-4L4 16z"/><path d="m13 7 4 4"/>',
  database: '<ellipse cx="12" cy="6" rx="8" ry="3"/><path d="M4 6v12c0 1.7 3.6 3 8 3s8-1.3 8-3V6M4 12c0 1.7 3.6 3 8 3s8-1.3 8-3"/>',
  wrench: '<path d="M14.5 5.5a4.5 4.5 0 0 0 5.6 5.6L12 19.2a2.3 2.3 0 0 1-3.2-3.2z"/><path d="M14.5 5.5 17 3l4 4-2.5 2.5"/>',
  puzzle: '<path d="M10 4h4v2.5a1.5 1.5 0 0 0 3 0V4h3v6h-2.5a1.5 1.5 0 0 0 0 3H20v7h-6v-2.5a1.5 1.5 0 0 0-3 0V20H4v-7h2.5a1.5 1.5 0 0 0 0-3H4V4z"/>',
  gear: '<circle cx="12" cy="12" r="3"/><path d="M12 2v3M12 19v3M2 12h3M19 12h3M4.9 4.9 7 7M17 17l2.1 2.1M4.9 19.1 7 17M17 7l2.1-2.1"/>',
  help: '<circle cx="12" cy="12" r="9"/><path d="M9.5 9.5a2.5 2.5 0 1 1 3.5 2.3c-.6.3-1 .9-1 1.6V14M12 17v.5"/>',
  file: '<path d="M6 3h8l4 4v14H6z"/><path d="M14 3v4h4"/>',
  link: '<path d="M10 14a4 4 0 0 0 5.7 0l3-3a4 4 0 0 0-5.7-5.7l-1 1"/><path d="M14 10a4 4 0 0 0-5.7 0l-3 3a4 4 0 0 0 5.7 5.7l1-1"/>',
  image: '<rect x="3" y="5" width="18" height="14" rx="2"/><circle cx="9" cy="10" r="1.8"/><path d="m21 16-5-5-9 8"/>',
};
const svg = (name) => `<svg viewBox="0 0 24 24" aria-hidden="true">${ICONS[name] || ""}</svg>`;
const I = (name) => { const e = document.createElement("i"); e.dataset.icon = name; e.innerHTML = svg(name); return e; };
function hydrateIcons(root = document) { root.querySelectorAll("i[data-icon]").forEach((e) => { if (!e.firstChild) e.innerHTML = svg(e.dataset.icon); }); }

function h(tag, attrs, ...kids) {
  const e = document.createElement(tag);
  for (const [k, v] of Object.entries(attrs || {})) {
    if (v == null || v === false) continue;
    if (k.startsWith("on")) e.addEventListener(k.slice(2), v);
    else if (k === "class") e.className = v;
    else if (k in e && k !== "list" && k !== "style") e[k] = v;
    else e.setAttribute(k, v === true ? "" : v);
  }
  e.append(...kids.flat().filter((x) => x != null && x !== false));
  return e;
}

/* ===================================================================================== Messages */
const problems = [];
function say(text, bad) {
  const m = $("stMsg");
  m.textContent = text || ""; m.classList.toggle("bad", !!bad);
  clearTimeout(say.t);
  if (text) say.t = setTimeout(() => { m.textContent = ""; }, bad ? 12000 : 6000);
  if (bad && text) {
    problems.push({ at: new Date(), text });
    $("stDiag").lastChild.textContent = `Diagnostics: ${problems.length}`;
    $("stDiag").classList.add("has");
  }
}
function busy(text) { const b = $("busy"); b.textContent = text || ""; b.hidden = !text; }

// A modal: resolves to the value of the button pressed ("" when closed with Esc).
function modal(title, body, buttons = [{ label: "Close", value: "ok", solid: true }]) {
  const d = $("msgDialog");
  $("msgTitle").textContent = title;
  $("msgBody").replaceChildren(...[].concat(body));
  $("msgButtons").replaceChildren(...buttons.map((b) => h("button", { value: b.value, class: "btn" + (b.solid ? " solid" : "") }, b.label)));
  return new Promise((resolve) => { d.onclose = () => resolve(d.returnValue); d.returnValue = ""; d.showModal(); });
}
async function confirmBox(title, text, yes = "Remove") {
  return (await modal(title, h("p", { class: "muted" }, text), [{ label: "Cancel", value: "no" }, { label: yes, value: "yes", solid: true }])) === "yes";
}
async function promptBox(title, label, value) {
  const input = h("input", { type: "text", value: value || "" });
  setTimeout(() => { input.focus(); input.select(); }, 0);
  const r = await modal(title, h("label", {}, label, input), [{ label: "Cancel", value: "no" }, { label: "OK", value: "yes", solid: true }]);
  return r === "yes" ? input.value.trim() : null;
}

async function getJson(url, signal) {
  const r = await fetch(url, { signal });
  if (r.status === 401) { location.assign("/login"); throw new Error("Sign in first."); }
  if (!r.ok) throw new Error((await r.json().catch(() => ({}))).message || `The server answered ${r.status}`);
  return r.json();
}

/* ===================================================================================== Map */
const BASEMAPS = {
  imagery: { name: "Satellite (Esri)", tiles: ["https://server.arcgisonline.com/ArcGIS/rest/services/World_Imagery/MapServer/tile/{z}/{y}/{x}"], maxzoom: 18, attribution: "Imagery © Esri" },
  osm: { name: "OpenStreetMap", tiles: ["https://tile.openstreetmap.org/{z}/{x}/{y}.png"], maxzoom: 19, attribution: "© OpenStreetMap contributors" },
  dark: { name: "Dark (CARTO)", tiles: ["https://a.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}.png", "https://b.basemaps.cartocdn.com/dark_all/{z}/{x}/{y}.png"], maxzoom: 19, attribution: "© OpenStreetMap contributors © CARTO" },
};
const base = Object.assign({ key: "imagery", visible: true, opacity: 1, brightnessMin: 0, brightnessMax: 1, saturation: 0, contrast: 0, hue: 0, background: "#0b1120" }, store.get("basemap", {}));
if (!(base.key in BASEMAPS) && base.key !== "none") base.key = "imagery";

const map = new maplibregl.Map({
  container: "map",
  style: {
    version: 8,
    glyphs: "/editor/vendor/fonts/{fontstack}/{range}.pbf",
    sources: Object.fromEntries(Object.entries(BASEMAPS).map(([k, b]) => [k, { type: "raster", tileSize: 256, tiles: b.tiles, maxzoom: b.maxzoom, attribution: b.attribution }])),
    layers: [
      { id: "background", type: "background", paint: { "background-color": base.background } },
      ...Object.keys(BASEMAPS).map((k) => ({ id: "base-" + k, type: "raster", source: k, layout: { visibility: "none" } })),
    ],
  },
  bounds: PLATEAU,
  maxPitch: 75,
  attributionControl: { compact: true },
  preserveDrawingBuffer: true, // Project → Export map image
});
const nav = new maplibregl.NavigationControl({ showCompass: false });
const scale = new maplibregl.ScaleControl({ unit: "metric" });
map.addControl(nav, "top-right");
map.addControl(scale, "bottom-right");

function applyBasemap() {
  for (const k of Object.keys(BASEMAPS)) {
    const id = "base-" + k;
    map.setLayoutProperty(id, "visibility", base.visible && base.key === k ? "visible" : "none");
    map.setPaintProperty(id, "raster-opacity", base.opacity);
    map.setPaintProperty(id, "raster-brightness-min", base.brightnessMin);
    map.setPaintProperty(id, "raster-brightness-max", base.brightnessMax);
    map.setPaintProperty(id, "raster-saturation", base.saturation);
    map.setPaintProperty(id, "raster-contrast", base.contrast);
    map.setPaintProperty(id, "raster-hue-rotate", base.hue);
  }
  map.setPaintProperty("background", "background-color", base.background);
  store.set("basemap", base);
}
function setBasemap(key) { base.key = key; base.visible = key !== "none"; applyBasemap(); renderAll(); renderBasePop(); }

/* ===================================================================================== Layers
 * layers[0] is drawn on top. Each layer has a GeoJSON source and up to five map layers: fill +
 * outline for polygons, line, circle for points, and a label. The basemap and background are
 * shown as the last two cards and are not in this list. */
const layers = [];
let seq = 0, colorSeq = 0, selected = null;

const SERVER = {
  parcels: { name: "Parcels", url: "/api/v1/parcels.geojson", minzoom: 12, limit: 5000, color: "#ef4444", geom: "polygon", fill: 0.08, label: "",
    fields: ["parcel_number", "property_number", "status", "area", "parcel_area", "job_id"], statuses: ["posted", "draft", "submitted", "retired", "superseded", "all"] },
  beacons: { name: "Beacons", url: "/api/v1/beacons.geojson", minzoom: 15, limit: 5000, color: "#f8fafc", geom: "point", params: { control: "false" }, fields: ["number", "is_control", "easting", "northing"] },
  control: { name: "Control points", url: "/api/v1/beacons.geojson", minzoom: 10, limit: 5000, color: "#facc15", geom: "point", params: { control: "true" }, fields: ["number", "is_control", "easting", "northing"], label: "number" },
};

function addLayer(spec) {
  const id = "L" + ++seq;
  const l = {
    id, name: spec.name, kind: spec.kind, geom: spec.geom || "mixed", color: spec.color || PALETTE[colorSeq++ % PALETTE.length],
    opacity: 1, fill: spec.fill ?? 0.3, outline: 1.2, lineWidth: 2, radius: spec.geom === "point" ? 3.5 : 4, label: spec.label || "", labelSize: 11,
    minzoom: 0, maxzoom: 24, visible: true, fields: spec.fields || [], server: spec.server || null, status: spec.status || "posted",
    data: spec.data || empty(), count: null, note: "",
  };
  map.addSource(id, { type: "geojson", data: l.data });
  const poly = l.geom === "polygon" || l.geom === "mixed", line = l.geom === "line" || l.geom === "mixed", point = l.geom === "point" || l.geom === "mixed";
  if (poly) {
    map.addLayer({ id: id + "-fill", type: "fill", source: id, filter: IS_POLY, paint: {} });
    map.addLayer({ id: id + "-outline", type: "line", source: id, filter: IS_POLY, paint: {} });
  }
  if (line) map.addLayer({ id: id + "-line", type: "line", source: id, filter: IS_LINE, paint: {} });
  if (point) map.addLayer({ id: id + "-circle", type: "circle", source: id, filter: IS_POINT, paint: { "circle-stroke-color": "#0b1120", "circle-stroke-width": 1 } });
  map.addLayer({ id: id + "-label", type: "symbol", source: id, layout: {
    "text-field": "", "text-font": FONT, "text-variable-anchor": ["center", "top", "bottom"], "text-radial-offset": 0.6,
  }, paint: { "text-color": "#f8fafc", "text-halo-color": "#0b1120", "text-halo-width": 1.4 } });
  layers.unshift(l);
  styleLayer(l);
  restack();
  select(l.id, false);
  return l;
}

const subLayers = (l) => ["-fill", "-outline", "-line", "-circle", "-label"].map((s) => l.id + s).filter((x) => map.getLayer(x));
// Shapes stack in list order; every label sits above every shape; the highlight above all.
function restack() {
  for (const l of [...layers].reverse()) for (const s of subLayers(l)) if (!s.endsWith("-label")) map.moveLayer(s);
  for (const l of [...layers].reverse()) map.moveLayer(l.id + "-label");
  for (const s of ["hl-fill", "hl-line", "hl-point"]) if (map.getLayer(s)) map.moveLayer(s);
}

function styleLayer(l) {
  const vis = l.visible ? "visible" : "none", o = l.opacity;
  const set = (id, k, v) => { if (map.getLayer(id)) map.setPaintProperty(id, k, v); };
  for (const s of subLayers(l)) {
    map.setLayoutProperty(s, "visibility", s.endsWith("-label") ? (l.visible && l.label ? "visible" : "none") : vis);
    map.setLayerZoomRange(s, l.minzoom, l.maxzoom);
  }
  set(l.id + "-fill", "fill-color", l.color); set(l.id + "-fill", "fill-opacity", l.fill * o);
  set(l.id + "-outline", "line-color", l.color); set(l.id + "-outline", "line-width", l.outline); set(l.id + "-outline", "line-opacity", o);
  set(l.id + "-line", "line-color", l.color); set(l.id + "-line", "line-width", l.lineWidth); set(l.id + "-line", "line-opacity", o);
  set(l.id + "-circle", "circle-color", l.color); set(l.id + "-circle", "circle-radius", l.radius); set(l.id + "-circle", "circle-opacity", o); set(l.id + "-circle", "circle-stroke-opacity", o);
  set(l.id + "-label", "text-opacity", o);
  map.setLayoutProperty(l.id + "-label", "text-field", l.label ? ["to-string", ["get", l.label]] : "");
  map.setLayoutProperty(l.id + "-label", "text-size", l.labelSize);
}

async function removeLayer(l, ask = true) {
  if (ask && !(await confirmBox("Remove layer", `Remove “${l.name}” from the map?${l.server ? " You can add it again from the Browser." : " The file stays on your computer."}`))) return;
  if (l.abort) l.abort.abort();
  for (const s of subLayers(l)) map.removeLayer(s);
  map.removeSource(l.id);
  layers.splice(layers.indexOf(l), 1);
  if (selected === l.id) selected = null;
  renderAll();
}

function moveLayer(l, to) {
  const i = layers.indexOf(l);
  if (to < 0 || to >= layers.length || to === i) return;
  layers.splice(i, 1); layers.splice(to, 0, l);
  restack(); renderAll();
}

function zoomTo(l) {
  if (l.server && !l.data.features.length) { map.fitBounds(PLATEAU, { padding: 20 }); return; }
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

function select(id, openStyle) {
  selected = id;
  if (openStyle) showStyle(true);
  renderAll();
}

/* ===================================================================================== Layer cards */
const byId = (id) => layers.find((l) => l.id === id);
const swatch = (l) => h("span", { class: "swatch" + (l.geom === "point" ? " point" : l.geom === "line" ? " line" : ""), style: `background:${l.color}` });
const iconBtn = (icon, title, onclick, extra = {}) => h("button", { type: "button", class: "ib" + (extra.danger ? " danger" : ""), title, "aria-label": title, disabled: extra.disabled, onclick: (e) => { e.stopPropagation(); onclick(e); } }, I(icon));
let dragId = null;

function opacityRow(value, oninput) {
  const val = h("span", { class: "val" }, value.toFixed(2));
  const range = h("input", { type: "range", min: 0, max: 1, step: 0.01, value, "aria-label": "Opacity", onclick: (e) => e.stopPropagation(),
    oninput: (e) => { val.textContent = Number(e.target.value).toFixed(2); oninput(Number(e.target.value)); } });
  return h("div", { class: "lop" }, h("span", {}, "Opacity"), range, val);
}

function layerCard(l, i) {
  const card = h("li", { class: "lcard" + (selected === l.id ? " sel" : ""), onclick: () => select(l.id), ondblclick: () => select(l.id, true) },
    h("div", { class: "ltop" },
      h("span", { class: "grip", title: "Drag to reorder", draggable: "true",
        ondragstart: (e) => { dragId = l.id; card.classList.add("dragging"); e.dataTransfer.effectAllowed = "move"; e.dataTransfer.setData("text/plain", l.id); },
        ondragend: () => { dragId = null; renderLayers(); } }, I("grip")),
      h("button", { type: "button", class: "ib eye" + (l.visible ? "" : " off"), title: l.visible ? "Hide" : "Show", onclick: (e) => { e.stopPropagation(); l.visible = !l.visible; styleLayer(l); if (l.visible) refreshServer(l); renderAll(); } }, I(l.visible ? "eye" : "eyeOff")),
      swatch(l),
      h("span", { class: "lname" + (l.visible ? "" : " off"), title: l.name }, l.name),
      h("span", { class: "ltag" }, l.server ? "server" : l.kind === "csv" ? "points" : "vector")),
    opacityRow(l.opacity, (v) => { l.opacity = v; styleLayer(l); }),
    l.note ? h("div", { class: "lnote" }, l.note) : null,
    h("div", { class: "lacts" },
      iconBtn("up", "Move up", () => moveLayer(l, i - 1), { disabled: i === 0 }),
      iconBtn("down", "Move down", () => moveLayer(l, i + 1), { disabled: i === layers.length - 1 }),
      iconBtn("zoomTo", "Zoom to layer", () => zoomTo(l)),
      iconBtn("sliders", "Style", () => select(l.id, true)),
      iconBtn("more", "More", (e) => layerMenu(l, e.currentTarget)),
      iconBtn("info", "Layer information", () => layerInfo(l)),
      iconBtn("trash", "Remove layer", () => removeLayer(l), { danger: true })));
  card.addEventListener("dragover", (e) => { if (dragId && dragId !== l.id) { e.preventDefault(); card.classList.add("dropbefore"); } });
  card.addEventListener("dragleave", () => card.classList.remove("dropbefore"));
  card.addEventListener("drop", (e) => { e.preventDefault(); const d = byId(dragId); if (d) { const to = layers.indexOf(l); moveLayer(d, layers.indexOf(d) < to ? to - 1 : to); } });
  return card;
}

function baseCards() {
  const b = h("li", { class: "lcard" + (selected === "basemap" ? " sel" : ""), onclick: () => select("basemap"), ondblclick: () => select("basemap", true) },
    h("div", { class: "ltop" },
      h("span", { class: "grip" }, ""),
      h("button", { type: "button", class: "ib eye" + (base.visible ? "" : " off"), title: base.visible ? "Hide" : "Show", disabled: base.key === "none",
        onclick: (e) => { e.stopPropagation(); base.visible = !base.visible; applyBasemap(); renderAll(); } }, I(base.visible && base.key !== "none" ? "eye" : "eyeOff")),
      h("span", { class: "swatch", style: "background:linear-gradient(135deg,#2f6b3a,#6b8f4e 50%,#a3926a)" }),
      h("span", { class: "lname" + (base.visible ? "" : " off") }, base.key === "none" ? "No basemap" : BASEMAPS[base.key].name),
      h("span", { class: "ltag" }, "basemap")),
    opacityRow(base.opacity, (v) => { base.opacity = v; applyBasemap(); }),
    h("div", { class: "lacts" }, iconBtn("stack", "Change basemap", () => toggleBasePop(true)), iconBtn("sliders", "Style", () => select("basemap", true))));
  const bg = h("li", { class: "lcard" + (selected === "background" ? " sel" : ""), onclick: () => select("background"), ondblclick: () => select("background", true) },
    h("div", { class: "ltop" }, h("span", { class: "grip" }, ""), h("span", { class: "ib eye" }, I("layers")),
      h("span", { class: "swatch", style: `background:${base.background};outline:1px solid var(--line2)` }), h("span", { class: "lname" }, "Background"), h("span", { class: "ltag" }, "basemap")));
  return [b, bg];
}

function renderLayers() {
  $("layers").replaceChildren(...layers.map(layerCard), ...baseCards());
}

function layerMenu(l, anchor) {
  closeMenus();
  const r = anchor.getBoundingClientRect();
  const items = [
    { label: "Rename…", icon: "edit", action: async () => { const n = await promptBox("Rename layer", "Name", l.name); if (n) { l.name = n; renderAll(); } } },
    { label: "Style…", icon: "sliders", action: () => select(l.id, true) },
    { label: "Save as GeoJSON", icon: "file", action: () => download(l), disabled: !l.data.features.length },
    "sep",
    { label: "Move to top", icon: "up", action: () => moveLayer(l, 0), disabled: layers.indexOf(l) === 0 },
    { label: "Move to bottom", icon: "down", action: () => moveLayer(l, layers.length - 1), disabled: layers.indexOf(l) === layers.length - 1 },
  ];
  const dd = dropdown(items);
  dd.classList.add("lmenu");
  dd.style.left = Math.min(r.left, innerWidth - 240) + "px"; dd.style.top = r.bottom + 4 + "px";
  document.body.append(dd);
  openFloating = dd;
}

function layerInfo(l) {
  const rows = [
    ["Source", l.server ? `Server: ${l.server.url}${l.server.statuses ? ` (status ${l.status})` : ""}` : `File (${l.kind}), kept in this browser`],
    ["Geometry", l.geom], ["Features", l.count == null ? "—" : l.count.toLocaleString()],
    ["Fields", l.fields.join(", ") || "—"], ["Extent (WGS84)", (F.bbox(l.data) || []).map((v) => v.toFixed(5)).join(", ") || "—"],
  ];
  if (l.server) rows.push(["Loads from zoom", String(l.server.minzoom)]);
  modal(l.name, h("table", {}, h("tbody", {}, ...rows.map(([k, v]) => h("tr", {}, h("td", { class: "muted" }, k), h("td", {}, v))))));
}

function download(l) {
  const blob = new Blob([JSON.stringify(l.data)], { type: "application/geo+json" });
  const a = h("a", { href: URL.createObjectURL(blob), download: l.name.replace(/[^\w.-]+/g, "_") + ".geojson" });
  document.body.append(a); a.click(); a.remove();
  setTimeout(() => URL.revokeObjectURL(a.href), 1000);
}

/* ===================================================================================== Style panel */
function showStyle(on) {
  $("stylePanel").hidden = !on;
  $("styleRail").classList.toggle("on", on);
  map.resize();
  if (on) renderStyle();
}

function slider(label, value, min, max, step, oninput, digits = 2) {
  const val = h("span", { class: "val" }, Number(value).toFixed(digits));
  return h("div", { class: "field" }, h("label", {}, label, val),
    h("input", { type: "range", min, max, step, value, "aria-label": label, oninput: (e) => { val.textContent = Number(e.target.value).toFixed(digits); oninput(Number(e.target.value)); } }));
}
const field = (label, input) => h("div", { class: "field" }, h("label", {}, label), input);

function renderStyle() {
  if ($("stylePanel").hidden) return;
  const body = $("styleBody");
  if (selected === "basemap") {
    $("styleTitle").textContent = "Style - Basemap";
    const sel = h("select", { onchange: (e) => setBasemap(e.target.value) },
      ...Object.entries(BASEMAPS).map(([k, b]) => h("option", { value: k, selected: k === base.key }, b.name)), h("option", { value: "none", selected: base.key === "none" }, "None"));
    body.replaceChildren(field("Basemap", sel),
      slider("Opacity", base.opacity, 0, 1, 0.01, (v) => { base.opacity = v; applyBasemap(); renderLayers(); }),
      slider("Brightness min", base.brightnessMin, 0, 1, 0.01, (v) => { base.brightnessMin = v; applyBasemap(); }),
      slider("Brightness max", base.brightnessMax, 0, 1, 0.01, (v) => { base.brightnessMax = v; applyBasemap(); }),
      slider("Saturation", base.saturation, -1, 1, 0.01, (v) => { base.saturation = v; applyBasemap(); }),
      slider("Contrast", base.contrast, -1, 1, 0.01, (v) => { base.contrast = v; applyBasemap(); }),
      slider("Hue rotate", base.hue, 0, 360, 1, (v) => { base.hue = v; applyBasemap(); }, 0),
      h("button", { type: "button", class: "btn", onclick: () => { Object.assign(base, { opacity: 1, brightnessMin: 0, brightnessMax: 1, saturation: 0, contrast: 0, hue: 0 }); applyBasemap(); renderAll(); } }, "Reset"));
    return;
  }
  if (selected === "background") {
    $("styleTitle").textContent = "Style - Background";
    body.replaceChildren(field("Colour", h("input", { type: "color", value: base.background, oninput: (e) => { base.background = e.target.value; applyBasemap(); renderLayers(); } })),
      h("p", { class: "muted" }, "Shows where the basemap has no tiles, or when the basemap is hidden."));
    return;
  }
  const l = byId(selected);
  if (!l) { $("styleTitle").textContent = "Style"; body.replaceChildren(h("p", { class: "empty" }, "Select a layer to style it.")); return; }
  $("styleTitle").textContent = "Style - " + l.name;
  const upd = () => { styleLayer(l); renderLayers(); renderLegend(); };
  const poly = l.geom === "polygon" || l.geom === "mixed", line = l.geom === "line" || l.geom === "mixed", point = l.geom === "point" || l.geom === "mixed";
  const zoomIn = (k) => h("input", { type: "number", min: 0, max: 24, step: 1, value: l[k], onchange: (e) => { l[k] = Math.max(0, Math.min(24, Number(e.target.value) || 0)); if (l.minzoom > l.maxzoom) l.maxzoom = l.minzoom; styleLayer(l); } });
  body.replaceChildren(...[
    l.server && l.server.statuses ? field("Parcel status", h("select", { onchange: (e) => { l.status = e.target.value; l.name = e.target.value === "posted" ? "Parcels" : `Parcels (${e.target.value})`; refreshServer(l, true); renderAll(); } },
      ...l.server.statuses.map((s) => h("option", { value: s, selected: s === l.status }, s)))) : null,
    field("Colour", h("input", { type: "color", value: l.color, oninput: (e) => { l.color = e.target.value; upd(); } })),
    slider("Layer opacity", l.opacity, 0, 1, 0.01, (v) => { l.opacity = v; styleLayer(l); renderLayers(); }),
    poly ? slider("Fill opacity", l.fill, 0, 1, 0.01, (v) => { l.fill = v; styleLayer(l); }) : null,
    poly ? slider("Outline width", l.outline, 0, 6, 0.1, (v) => { l.outline = v; styleLayer(l); }, 1) : null,
    line ? slider("Line width", l.lineWidth, 0.5, 10, 0.5, (v) => { l.lineWidth = v; styleLayer(l); }, 1) : null,
    point ? slider("Point size", l.radius, 1, 14, 0.5, (v) => { l.radius = v; styleLayer(l); }, 1) : null,
    field("Label field", h("select", { onchange: (e) => { l.label = e.target.value; styleLayer(l); } }, h("option", { value: "" }, "None"), ...l.fields.map((f) => h("option", { value: f, selected: f === l.label }, f)))),
    slider("Label size", l.labelSize, 8, 22, 1, (v) => { l.labelSize = v; styleLayer(l); }, 0),
    h("div", { class: "pair" }, field("Min zoom", zoomIn("minzoom")), field("Max zoom", zoomIn("maxzoom"))),
    l.server ? h("p", { class: "muted" }, `Loads for the area on screen from zoom ${l.server.minzoom}, up to ${l.server.limit.toLocaleString()} features.`) : null,
  ].filter(Boolean));
}

/* ===================================================================================== Legend */
function renderLegend() {
  const vis = layers.filter((l) => l.visible);
  $("legendBody").replaceChildren(...(vis.length ? vis.map((l) => [h("div", { class: "lgl" }, swatch(l), l.name),
    l.server && l.server.statuses ? h("div", { class: "lgsub" }, `status: ${l.status}`) : null]).flat()
    : [h("div", { class: "muted" }, "No visible layers.")]).filter(Boolean));
}
$("legendHead").addEventListener("click", () => {
  const open = $("legendHead").getAttribute("aria-expanded") !== "false";
  $("legendHead").setAttribute("aria-expanded", String(!open));
  $("legendBody").hidden = open;
});

/* ===================================================================================== Browser */
function addServerLayer(key, status) {
  const s = SERVER[key];
  const name = status && status !== "posted" ? `${s.name} (${status})` : s.name;
  const l = addLayer({ name, kind: "server", server: s, geom: s.geom, color: s.color, fill: s.fill, fields: s.fields, label: s.label, status });
  refreshServer(l, true);
  return l;
}
function renderBrowser() {
  const item = (icon, label, sub, onclick) => h("button", { type: "button", class: "bitem", onclick }, I(icon), label, sub ? h("small", {}, sub) : null);
  const add = (key, status) => () => { const l = addServerLayer(key, status); showLeft("layers"); say(`Added ${l.name}. It loads from zoom ${l.server.minzoom}.`); };
  $("browser").replaceChildren(
    h("div", { class: "bgroup" }, h("h3", {}, "PLAGIS server"),
      item("database", "Parcels", "posted", add("parcels", "posted")),
      item("database", "Parcels", "draft", add("parcels", "draft")),
      item("database", "Parcels", "submitted", add("parcels", "submitted")),
      item("database", "Parcels", "retired", add("parcels", "retired")),
      item("database", "Beacons", "zoom 15+", add("beacons")),
      item("database", "Control points", "zoom 10+", add("control"))),
    h("div", { class: "bgroup" }, h("h3", {}, "Files"),
      item("file", "Add files…", "GeoJSON, CSV, KML, SHP", () => $("fileInput").click())),
    h("div", { class: "bgroup" }, h("h3", {}, "Web"),
      item("link", "GeoJSON from a URL…", null, addFromUrl)),
    h("div", { class: "bgroup" }, h("h3", {}, "Basemaps"),
      ...Object.entries(BASEMAPS).map(([k, b]) => item("stack", b.name, base.key === k ? "in use" : null, () => { setBasemap(k); renderBrowser(); }))));
}
function showLeft(which) {
  $("leftPanel").hidden = false;
  document.querySelectorAll(".railbtn[data-left]").forEach((b) => b.classList.toggle("on", b.dataset.left === which));
  $("layersView").hidden = which !== "layers";
  $("browserView").hidden = which !== "browser";
  if (which === "browser") renderBrowser();
  map.resize();
}
function hideLeft() { $("leftPanel").hidden = true; document.querySelectorAll(".railbtn[data-left]").forEach((b) => b.classList.remove("on")); map.resize(); }
document.querySelectorAll(".railbtn[data-left]").forEach((b) => b.addEventListener("click", () => {
  if (!$("leftPanel").hidden && b.classList.contains("on")) hideLeft(); else showLeft(b.dataset.left);
}));
$("lpCollapse").addEventListener("click", hideLeft);
$("lpAdd").addEventListener("click", () => $("fileInput").click());
$("lpShowAll").addEventListener("click", () => { layers.forEach((l) => { l.visible = true; styleLayer(l); refreshServer(l); }); renderAll(); });
$("lpHideAll").addEventListener("click", () => { layers.forEach((l) => { l.visible = false; styleLayer(l); }); renderAll(); });
$("styleRail").addEventListener("click", () => showStyle($("stylePanel").hidden));
$("closeStyle").addEventListener("click", () => showStyle(false));

function renderAll() { renderLayers(); renderStyle(); renderLegend(); }

/* ===================================================================================== Server layers */
async function refreshServer(l, force) {
  if (!l.server || !l.visible) return;
  const s = l.server;
  if (map.getZoom() < s.minzoom) {
    const note = `Zoom in to see ${l.name.toLowerCase()}.`;
    if (l.note !== note || l.count !== null) { l.note = note; l.count = null; l.lastKey = null; l.data = empty(); map.getSource(l.id).setData(l.data); renderLayers(); }
    return;
  }
  const b = map.getBounds();
  const bbox = [b.getWest(), b.getSouth(), b.getEast(), b.getNorth()].map((v) => v.toFixed(6)).join(",");
  const key = `${bbox}|${l.status}`;
  if (!force && key === l.lastKey) return;
  l.lastKey = key;
  if (l.abort) l.abort.abort();
  l.abort = new AbortController();
  const params = new URLSearchParams({ bbox, limit: String(s.limit), ...(s.params || {}) });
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
    say(`${l.name}: ${e.message}`, true);
  }
  renderLayers();
}
let refreshTimer = 0;
map.on("moveend", () => { clearTimeout(refreshTimer); refreshTimer = setTimeout(() => layers.forEach((l) => refreshServer(l)), 150); });

/* ===================================================================================== Adding data */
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
  if (csv) for (const [id, idx] of [["xCol", item.xy ? item.xy.x : 0], ["yCol", item.xy ? item.xy.y : 1]])
    $(id).replaceChildren(...item.header.map((c, i) => h("option", { value: i, selected: i === idx }, c)));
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
  const k = (t) => ({ Polygon: "polygon", LineString: "line", Point: "point" })[t.replace("Multi", "")] || "mixed";
  const kinds = new Set(fc.features.map((f) => k(f.geometry.type)));
  return kinds.size === 1 ? [...kinds][0] : "mixed";
}

// Add read items ([{ name, fc, crs, kind, ... }]) as layers; `reread(opts)` re-reads a CSV with chosen columns.
async function addItems(items, label, reread) {
  for (const item of items) {
    let crs = item.crs;
    const projected = item.fc.features.length && !F.looksGeographic(item.fc);
    if (item.kind === "csv" || (projected && !crs)) {
      const why = item.needXY ? "Choose the columns that hold the coordinates." : projected ? "These coordinates are not longitude/latitude. Which system are they in?" : "Check the coordinate columns and system.";
      const a = await askCrs(item, why);
      if (!a) continue;
      if (item.kind === "csv" && reread && (item.needXY || a.x !== item.xy?.x || a.y !== item.xy?.y)) {
        try { Object.assign(item, await reread({ x: a.x, y: a.y })); } catch (e) { say(`${label}: ${e.message}`, true); continue; }
      }
      crs = a.crs;
    }
    try { if (crs && crs !== 4326) F.reproject(item.fc, crs); } catch (e) { say(`${item.name}: ${e.message}`, true); continue; }
    if (!item.fc.features.length) { say(`${item.name}: no features with a location.`, true); continue; }
    if (!F.looksGeographic(item.fc)) { say(`${item.name}: the coordinates are still not longitude/latitude. Check the coordinate system.`, true); continue; }
    const l = addLayer({ name: item.name, kind: item.kind, data: item.fc, geom: geomKind(item.fc), fields: fieldsOf(item.fc) });
    l.count = item.fc.features.length;
    if (item.skipped) l.note = `${item.skipped} rows had no usable coordinates.`;
    renderAll();
    if (store.get("zoomToNew", true)) zoomTo(l);
    say(`Added ${item.name}: ${l.count.toLocaleString()} features.`);
  }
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
  await addItems(items, file.name, async (opts) => F.readCsv(await file.text(), opts));
}
async function addFiles(list) { showLeft("layers"); for (const f of list) await addFile(f); }

async function addFromUrl() {
  const url = await promptBox("GeoJSON from a URL", "Address of a GeoJSON file or service", "https://");
  if (!url || url === "https://") return;
  busy("Loading…");
  try {
    const r = await fetch(url);
    if (!r.ok) throw new Error(`the server answered ${r.status}`);
    const name = decodeURIComponent(url.split(/[?#]/)[0].split("/").pop() || "").replace(/\.[^.]+$/, "") || "web layer";
    const parsed = F.readGeoJson(await r.text());
    busy();
    showLeft("layers");
    await addItems([{ name, ...parsed, kind: "geojson" }], name);
  } catch (e) {
    busy();
    say(`Could not load ${url}: ${e.message}. The site may not allow other sites to read it (CORS).`, true);
  }
}

$("fileInput").addEventListener("change", async (e) => { await addFiles([...e.target.files]); e.target.value = ""; });
const wrap = document.querySelector(".mapwrap");
let dragDepth = 0;
wrap.addEventListener("dragenter", (e) => { if (e.dataTransfer.types.includes("Files")) { dragDepth++; $("drop").hidden = false; e.preventDefault(); } });
wrap.addEventListener("dragover", (e) => { if (e.dataTransfer.types.includes("Files")) e.preventDefault(); });
wrap.addEventListener("dragleave", () => { if (--dragDepth <= 0) { dragDepth = 0; $("drop").hidden = true; } });
wrap.addEventListener("drop", (e) => { if (!e.dataTransfer.files.length) return; e.preventDefault(); dragDepth = 0; $("drop").hidden = true; addFiles([...e.dataTransfer.files]); });

/* ===================================================================================== Highlight + details */
function highlight(geoms) {
  const src = map.getSource("hl");
  if (src) src.setData({ type: "FeatureCollection", features: geoms.filter(Boolean).map((g) => ({ type: "Feature", properties: {}, geometry: g })) });
}

function showDetails(hits) {
  const body = $("detailsBody");
  if (!hits.length) { $("details").hidden = true; highlight([]); return; }
  body.replaceChildren(...hits.slice(0, 20).map(({ layer, f }) => {
    const props = Object.entries(f.properties || {}).filter(([k]) => !k.startsWith("_"));
    return h("div", { class: "feat" }, h("h4", {}, swatch(layer), layer.name),
      h("table", {}, h("tbody", {}, ...(props.length ? props : [["(no attributes)", ""]]).map(([k, v]) => h("tr", {}, h("td", {}, k), h("td", {}, v == null ? "" : String(v)))))));
  }));
  if (hits.length > 20) body.append(h("p", { class: "muted" }, `…and ${hits.length - 20} more.`));
  $("details").hidden = false;
  highlight(hits.slice(0, 20).map((x) => x.f.geometry));
}
$("closeDetails").addEventListener("click", () => { $("details").hidden = true; highlight([]); });

map.on("click", (e) => {
  closeMenus();
  const pad = 4, box = [[e.point.x - pad, e.point.y - pad], [e.point.x + pad, e.point.y + pad]];
  const ids = layers.filter((l) => l.visible).flatMap((l) => subLayers(l).filter((s) => !s.endsWith("-label")));
  const seen = new Set(), hits = [];
  for (const f of ids.length ? map.queryRenderedFeatures(box, { layers: ids }) : []) {
    const layer = byId(f.source);
    const key = f.source + ":" + (f.id ?? JSON.stringify(f.properties));
    if (layer && !seen.has(key)) { seen.add(key); hits.push({ layer, f }); }
  }
  hits.sort((a, b) => layers.indexOf(a.layer) - layers.indexOf(b.layer));
  showDetails(hits);
});

/* ===================================================================================== Search */
const toUtm = proj4("WGS84", F.CRS[32632].def);
const fromUtm = (x, y) => toUtm.inverse([x, y]);
let searchAbort = null, searchTimer = 0, searchHits = [];

function parseCoord(q) {
  const m = /^\s*(-?\d+(?:\.\d+)?)\s*[,;\s]\s*(-?\d+(?:\.\d+)?)\s*$/.exec(q);
  if (!m) return null;
  const a = Number(m[1]), b = Number(m[2]);
  if (Math.abs(a) <= 90 && Math.abs(b) <= 180) return { lon: b, lat: a, label: `${a}, ${b}`, sub: "Latitude, longitude" };
  if (a > 1000 && b > 1000) { const [lon, lat] = fromUtm(a, b); return { lon, lat, label: `E ${a}  N ${b}`, sub: "UTM 32N easting, northing" }; }
  return null;
}

function renderResults() {
  const box = $("searchResults");
  if (!searchHits.length) { box.hidden = true; return; }
  let group = null;
  const kids = [];
  searchHits.forEach((r, i) => {
    if (r.group !== group) { group = r.group; kids.push(h("div", { class: "rhead" }, group)); }
    kids.push(h("button", { type: "button", class: "result" + (i === 0 ? " on" : ""), onmousedown: (e) => { e.preventDefault(); pickResult(r); } }, r.label, r.sub ? h("small", {}, r.sub) : null));
  });
  box.replaceChildren(...kids);
  box.hidden = document.activeElement !== $("search");
}

function pickResult(r) {
  $("searchResults").hidden = true;
  const b = F.bbox({ features: [{ geometry: JSON.parse(JSON.stringify(r.geometry)) }] });
  if (b[0] === b[2] && b[1] === b[3]) map.flyTo({ center: [b[0], b[1]], zoom: 18 });
  else map.fitBounds([[b[0], b[1]], [b[2], b[3]]], { padding: 80, maxZoom: 19 });
  if (r.props) showDetails([{ layer: r.layer || { name: r.group, color: "#facc15", geom: r.geometry.type === "Point" ? "point" : "polygon" }, f: { properties: r.props, geometry: r.geometry } }]);
  else highlight([r.geometry]);
}

async function runSearch(q) {
  searchHits = [];
  const c = parseCoord(q);
  if (c) searchHits.push({ group: "Go to", label: c.label, sub: c.sub, geometry: { type: "Point", coordinates: [c.lon, c.lat] } });
  const low = q.toLowerCase();
  if (low.length >= 2 && !c) {
    for (const l of layers) {
      let n = 0;
      for (const f of l.data.features) {
        const hit = Object.entries(f.properties || {}).find(([, v]) => v != null && String(v).toLowerCase().includes(low));
        if (!hit) continue;
        searchHits.push({ group: "In " + l.name, label: String(hit[1]), sub: hit[0], geometry: f.geometry, props: f.properties, layer: l });
        if (++n >= 5) break;
      }
    }
  }
  renderResults();
  if (low.length < 2 || c) return;
  if (searchAbort) searchAbort.abort();
  searchAbort = new AbortController();
  const sig = searchAbort.signal;
  const utmGeom = (g) => F.mapCoords(JSON.parse(JSON.stringify(g)), (p) => fromUtm(p[0], p[1]));
  const soft = (p) => p.catch((e) => { if (e.name === "AbortError") throw e; return []; });
  try {
    const [parcels, beacons] = await Promise.all([
      soft(getJson(`/api/v1/parcels/search?q=${encodeURIComponent(q)}`, sig)),
      soft(getJson(`/api/v1/beacons/search?q=${encodeURIComponent(q)}`, sig)),
    ]);
    for (const p of (parcels || []).slice(0, 8)) if (p.geometry) searchHits.push({ group: "Parcels (server)", label: p.parcel_number || "(no UPIN)", sub: p.status || "", geometry: utmGeom(p.geometry), props: { parcel_number: p.parcel_number, status: p.status, id: p.id } });
    for (const b of (beacons || []).slice(0, 8)) searchHits.push({ group: "Beacons (server)", label: b.number, sub: `E ${b.easting}  N ${b.northing}`, geometry: { type: "Point", coordinates: fromUtm(b.easting, b.northing) }, props: { number: b.number, easting: b.easting, northing: b.northing, is_control: b.is_control } });
    if (!sig.aborted) renderResults();
  } catch (e) { if (e.name !== "AbortError") say("Search: " + e.message, true); }
}
$("search").addEventListener("input", (e) => { clearTimeout(searchTimer); const q = e.target.value.trim(); if (!q) { searchHits = []; renderResults(); return; } searchTimer = setTimeout(() => runSearch(q), 250); });
$("search").addEventListener("keydown", (e) => { if (e.key === "Enter" && searchHits[0]) pickResult(searchHits[0]); if (e.key === "Escape") { $("searchResults").hidden = true; e.target.blur(); } });
$("search").addEventListener("blur", () => setTimeout(() => { $("searchResults").hidden = true; }, 150));
$("search").addEventListener("focus", () => { if (searchHits.length) $("searchResults").hidden = false; });

/* ===================================================================================== Map buttons */
function set3D(on) { map.easeTo({ pitch: on ? 60 : 0, duration: 700 }); }
$("dimBtn").addEventListener("click", () => set3D(map.getPitch() < 5));
$("northBtn").addEventListener("click", () => map.easeTo({ bearing: 0, duration: 500 }));
function toggleFullscreen() { if (document.fullscreenElement) document.exitFullscreen(); else document.documentElement.requestFullscreen().catch(() => say("Fullscreen is not allowed here.", true)); }
$("fsBtn").addEventListener("click", toggleFullscreen);
const BASE_CHOICES = () => [...Object.entries(BASEMAPS).map(([k, b]) => [k, b.name]), ["none", "None"]];
function renderBasePop() {
  $("basePop").replaceChildren(h("div", { class: "mlabel" }, "Basemap"),
    ...BASE_CHOICES().map(([k, name]) => h("button", { type: "button", class: "mi", onclick: (e) => { e.stopPropagation(); setBasemap(k); closeMenus(); } }, h("span", { class: "tick" }, base.key === k ? "✓" : ""), name)));
}
function toggleBasePop(on) { closeMenus(); if (!on) return; renderBasePop(); $("basePop").hidden = false; $("baseBtn").classList.add("on"); openFloating = $("basePop"); }
$("baseBtn").addEventListener("click", (e) => { e.stopPropagation(); toggleBasePop($("basePop").hidden); });
map.on("rotate", () => { $("northBtn").querySelector("i").style.transform = `rotate(${-map.getBearing()}deg)`; });

/* ===================================================================================== Status bar */
const COORD_FORMATS = ["dd", "dms", "utm", "minna"];
const COORD_NAMES = { dd: "Decimal degrees", dms: "Degrees, minutes, seconds", utm: "UTM 32N (fabric)", minna: "Minna / Nigeria Mid Belt" };
let coordFmt = store.get("coords", "dd");
const toMinna = proj4("WGS84", F.CRS[26392].def);
const dms = (v, pos, neg) => { const a = Math.abs(v), d = Math.floor(a), m = Math.floor((a - d) * 60), s = ((a - d) * 60 - m) * 60; return `${d}°${String(m).padStart(2, "0")}′${s.toFixed(2).padStart(5, "0")}″${v >= 0 ? pos : neg}`; };
function fmtCoord(lng, lat) {
  if (coordFmt === "dms") return `${dms(lat, "N", "S")} ${dms(lng, "E", "W")}`;
  if (coordFmt === "utm") { const [x, y] = toUtm.forward([lng, lat]); return `E ${x.toFixed(2)} N ${y.toFixed(2)} (UTM 32N)`; }
  if (coordFmt === "minna") { const [x, y] = toMinna.forward([lng, lat]); return `E ${x.toFixed(2)} N ${y.toFixed(2)} (Mid Belt)`; }
  return `${lng.toFixed(6)}, ${lat.toFixed(6)}`;
}
let lastPointer = null;
map.on("mousemove", (e) => { lastPointer = e.lngLat; $("stCoords").textContent = "Coords: " + fmtCoord(e.lngLat.lng, e.lngLat.lat); });
map.getCanvas().addEventListener("mouseleave", () => { $("stCoords").textContent = "Coords: —"; });
function setCoordFmt(f) { coordFmt = f; store.set("coords", f); if (lastPointer) $("stCoords").textContent = "Coords: " + fmtCoord(lastPointer.lng, lastPointer.lat); say("Coordinates: " + COORD_NAMES[f]); }
$("stCoords").addEventListener("click", () => setCoordFmt(COORD_FORMATS[(COORD_FORMATS.indexOf(coordFmt) + 1) % COORD_FORMATS.length]));
let was3d = null;
function updateView() {
  const b = map.getBounds();
  $("stZoom").textContent = `Zoom: ${map.getZoom().toFixed(2)}`;
  $("stBearing").textContent = `Bearing: ${map.getBearing().toFixed(1)}°`;
  $("stPitch").textContent = `Pitch: ${map.getPitch().toFixed(1)}°`;
  $("stBbox").textContent = `BBox: ${[b.getWest(), b.getSouth(), b.getEast(), b.getNorth()].map((v) => v.toFixed(4)).join(", ")}`;
  const on3d = map.getPitch() >= 5;
  if (on3d !== was3d) {
    was3d = on3d;
    $("dimBtn").classList.toggle("on", on3d);
    $("dimBtn").title = on3d ? "Switch to 2D view" : "Switch to 3D view";
    $("dimBtn").replaceChildren(I(on3d ? "map" : "cube"));
  }
}
map.on("move", updateView);
$("stDiag").addEventListener("click", () => modal("Diagnostics", problems.length
  ? h("table", {}, h("tbody", {}, ...problems.slice(-50).reverse().map((p) => h("tr", {}, h("td", { class: "muted" }, p.at.toLocaleTimeString()), h("td", {}, p.text)))))
  : h("p", { class: "muted" }, "No problems this session.")));

/* ===================================================================================== Menus */
let openFloating = null;
function closeMenus() {
  document.querySelectorAll(".menu.open").forEach((m) => m.classList.remove("open"));
  document.querySelectorAll(".menu .dropdown").forEach((d) => d.remove());
  if (openFloating) { if (openFloating.classList.contains("lmenu")) openFloating.remove(); else openFloating.hidden = true; openFloating = null; }
  $("baseBtn").classList.remove("on");
}
function dropdown(items) {
  return h("div", { class: "dropdown", role: "menu", onclick: (e) => e.stopPropagation() }, ...items.map((it) => {
    if (it === "sep") return h("div", { class: "msep" });
    if (it.heading) return h("div", { class: "mlabel" }, it.heading);
    return h("button", { type: "button", class: "mi", role: "menuitem", disabled: it.disabled, title: it.title,
      onclick: () => { closeMenus(); if (it.action) it.action(); } },
      it.checked !== undefined ? h("span", { class: "tick" }, it.checked ? "✓" : "") : it.icon ? I(it.icon) : h("span", { class: "tick" }),
      it.label, it.key ? h("span", { class: "key" }, it.key) : null);
  }));
}
const panelOpen = (id) => !$(id).hidden;
const toggleLegend = () => { $("legend").hidden = !$("legend").hidden; };
const MENUS = [
  { label: "Project", icon: "project", items: () => [
    { label: "Export map image (PNG)", icon: "image", action: exportImage },
    { label: "Remove all added files…", icon: "trash", disabled: !layers.some((l) => !l.server), action: async () => {
      if (await confirmBox("Remove added files", "Remove every layer added from a file or URL? Server layers stay.")) for (const l of layers.filter((x) => !x.server)) await removeLayer(l, false);
    } },
    "sep", { heading: "Planned" },
    { label: "Save / open projects", disabled: true, title: "Milestone 3 in docs/geo3d-todo.md" },
    { label: "Print layout (PDF)", disabled: true, title: "See docs/geo3d-todo.md" },
  ] },
  { label: "Edit", icon: "edit", items: () => {
    const l = byId(selected);
    return [
      { label: "Rename layer…", disabled: !l, action: async () => { const n = await promptBox("Rename layer", "Name", l.name); if (n) { l.name = n; renderAll(); } } },
      { label: "Remove layer", key: "Del", disabled: !l, action: () => removeLayer(l) },
      { label: "Clear highlight and details", key: "Esc", action: () => { $("details").hidden = true; highlight([]); } },
    ];
  } },
  { label: "View", icon: "eye", items: () => [
    { label: "Layers panel", checked: panelOpen("leftPanel"), action: () => (panelOpen("leftPanel") ? hideLeft() : showLeft("layers")) },
    { label: "Style panel", checked: panelOpen("stylePanel"), action: () => showStyle(!panelOpen("stylePanel")) },
    { label: "Legend", checked: panelOpen("legend"), action: toggleLegend },
    "sep",
    { label: "North up", key: "N", action: () => map.easeTo({ bearing: 0 }) },
    { label: "Top-down", key: "U", action: () => map.easeTo({ pitch: 0 }) },
    { label: "Plateau extent", key: "R", action: () => map.fitBounds(PLATEAU, { padding: 20, bearing: 0, pitch: 0 }) },
    { label: map.getPitch() >= 5 ? "2D view" : "3D view", key: "3", action: () => set3D(map.getPitch() < 5) },
    { label: "Fullscreen", action: toggleFullscreen },
    "sep", { heading: "Basemap" },
    ...BASE_CHOICES().map(([k, name]) => ({ label: name, checked: base.key === k, action: () => setBasemap(k) })),
  ] },
  { label: "Add Data", icon: "database", items: () => [
    { label: "Files…", icon: "file", key: "Ctrl+O", action: () => $("fileInput").click() },
    { label: "GeoJSON from a URL…", icon: "link", action: addFromUrl },
    { label: "Server data (Browser)…", icon: "folder", action: () => showLeft("browser") },
    "sep", { heading: "Planned" },
    { label: "GeoTIFF / sheet georeferencer", disabled: true }, { label: "WMS / WMTS / ArcGIS services", disabled: true },
  ] },
  { label: "Processing", icon: "wrench", items: () => [
    { heading: "Planned (docs/geo3d-todo.md §7)" },
    { label: "Buffer", disabled: true }, { label: "Clip / intersect / union", disabled: true }, { label: "Dissolve", disabled: true },
    { label: "Check validity / topology", disabled: true }, { label: "Hillshade / contours", disabled: true },
  ] },
  { label: "Controls", icon: "sliders", items: () => [
    { label: "Zoom buttons", checked: map.hasControl(nav), action: () => (map.hasControl(nav) ? map.removeControl(nav) : map.addControl(nav, "top-right")) },
    { label: "Scale bar", checked: map.hasControl(scale), action: () => (map.hasControl(scale) ? map.removeControl(scale) : map.addControl(scale, "bottom-right")) },
    { label: "Legend", checked: panelOpen("legend"), action: toggleLegend },
    "sep", { heading: "Planned" }, { label: "Measure distance / area", disabled: true }, { label: "Coordinate grid", disabled: true },
  ] },
  { label: "Plugins", icon: "puzzle", items: () => [{ heading: "None installed" }, { label: "Plugins are not planned yet", disabled: true }] },
  { label: "Settings", icon: "gear", items: () => [
    { heading: "Coordinates in the status bar" },
    ...COORD_FORMATS.map((f) => ({ label: COORD_NAMES[f], checked: coordFmt === f, action: () => setCoordFmt(f) })),
    "sep",
    { label: "Zoom to new layers", checked: store.get("zoomToNew", true), action: () => store.set("zoomToNew", !store.get("zoomToNew", true)) },
  ] },
  { label: "Help", icon: "help", items: () => [
    { label: "Keyboard shortcuts", key: "?", action: showShortcuts },
    { label: "About Geo3D", action: () => modal("About Geo3D", [h("p", {}, "Geo3D is the GIS workspace of the PLAGIS cadastre system: the fabric's parcels and beacons, your own files, basemaps, and (next) 3D terrain."),
      h("p", { class: "muted" }, "Files you add are read in this browser and are not sent to the server.")]) },
  ] },
];
$("menus").replaceChildren(...MENUS.map((m) => {
  const el = h("div", { class: "menu" });
  const open = () => { closeMenus(); el.classList.add("open"); el.append(dropdown(m.items())); };
  const btn = h("button", { type: "button", class: "menubtn", "aria-haspopup": "true",
    onclick: (e) => { e.stopPropagation(); if (el.classList.contains("open")) closeMenus(); else open(); },
    onmouseenter: () => { if (document.querySelector(".menu.open") && !el.classList.contains("open")) open(); } }, I(m.icon), m.label);
  el.append(btn);
  return el;
}));
document.addEventListener("click", closeMenus);

function exportImage() {
  try {
    const url = map.getCanvas().toDataURL("image/png");
    const a = h("a", { href: url, download: `geo3d-${new Date().toISOString().slice(0, 10)}.png` });
    document.body.append(a); a.click(); a.remove();
    say("Map image saved.");
  } catch (e) { say("Could not export the image (a basemap may not allow it). Try the OpenStreetMap basemap or None.", true); }
}

const SHORTCUTS = [["N", "North up"], ["U", "Top-down (2D)"], ["3", "Toggle 3D view"], ["R", "Zoom to Plateau State"], ["Ctrl+O", "Add files"], ["Del", "Remove the selected layer"], ["Esc", "Close menus, clear highlight"], ["?", "This list"]];
function showShortcuts() { modal("Keyboard shortcuts", h("table", {}, h("tbody", {}, ...SHORTCUTS.map(([k, v]) => h("tr", {}, h("td", {}, h("kbd", {}, k)), h("td", {}, v)))))); }

document.addEventListener("keydown", (e) => {
  if (e.target.closest("input, select, textarea, dialog")) return;
  if ((e.ctrlKey || e.metaKey) && e.key.toLowerCase() === "o") { e.preventDefault(); $("fileInput").click(); return; }
  if (e.ctrlKey || e.metaKey || e.altKey) return;
  const k = e.key;
  if (k === "Escape") { closeMenus(); $("details").hidden = true; highlight([]); }
  else if (k === "n" || k === "N") map.easeTo({ bearing: 0 });
  else if (k === "u" || k === "U") map.easeTo({ pitch: 0 });
  else if (k === "3") set3D(map.getPitch() < 5);
  else if (k === "r" || k === "R") map.fitBounds(PLATEAU, { padding: 20, bearing: 0, pitch: 0 });
  else if (k === "?") showShortcuts();
  else if (k === "Delete" && byId(selected)) removeLayer(byId(selected));
});

/* ===================================================================================== Start */
hydrateIcons();
map.once("style.load", () => {
  applyBasemap();
  map.addSource("hl", { type: "geojson", data: empty() });
  map.addLayer({ id: "hl-fill", type: "fill", source: "hl", filter: IS_POLY, paint: { "fill-color": "#facc15", "fill-opacity": 0.18 } });
  map.addLayer({ id: "hl-line", type: "line", source: "hl", filter: ["!", IS_POINT], paint: { "line-color": "#facc15", "line-width": 3 } });
  map.addLayer({ id: "hl-point", type: "circle", source: "hl", filter: IS_POINT, paint: { "circle-color": "rgba(0,0,0,0)", "circle-radius": 9, "circle-stroke-color": "#facc15", "circle-stroke-width": 3 } });
  addServerLayer("parcels", "posted");
  addServerLayer("beacons");
  selected = null;
  renderAll();
  updateView();
});
fetch("/api/v1/me").then((r) => (r.ok ? r.json() : null)).then((me) => { if (me) $("me").textContent = me.username || me.subject || ""; }).catch(() => {});
