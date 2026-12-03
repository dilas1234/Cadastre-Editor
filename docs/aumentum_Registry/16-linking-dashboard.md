# 16 — Linking dashboard (design for implementation)

Today, checking or repairing the link between a Registry file and its Cadastre parcel means running SQL by hand:
`SELECT … FROM LRS43.LRSAdmin.lr_spatial_unit WHERE refnum = …` in SSMS on .5, then
`SELECT … FROM cadastre.parcel_attribute …` on .11, then comparing the two by eye. Writing a link by hand in either
database is worse: it skips every rule the Registry and the Cadastre enforce, and leaves no audit trail.

This document specifies a **Linking dashboard** in the Cadastre web app that replaces those queries. An authorised
officer finds a file, sees both halves of its link side by side with a plain verdict, and links, relinks or
unlinks it through the server, which applies the rules and records who did what and why. Nobody needs database
access to do it.

It builds on what the server already has (§4); most of the hard part (the Registry writes and their rules) exists.
What is missing is one read endpoint that returns both halves with a verdict, a few guarded actions with reasons,
and the screens.

Related: [07 Integrations](07-integrations.md) §3.3–3.5 (the calls and the field mapping),
[04 Workflows](04-workflows.md), [15 Resilience and recovery](15-resilience-and-recovery.md).
The read-only script `scripts/check-file-link.sh` (Dec 2026) is the working prototype of the dashboard's read side.

## 1. What a link is

A link joins **one Registry property (a file, e.g. `PL58483`) to one Cadastre parcel (a UPIN, `PL` + 12 digits)**.
It is stored twice, once on each side, and is only sound when both halves agree.

### 1.1 Registry half (.5, `LRS43.LRSAdmin.lr_spatial_unit`)

Only the **current version** of the property counts: `end_lifespan_version IS NULL`. Earlier versions stay in the
table as history, so one file number can have several rows.

| Column (HQL `SpatialUnit`) | Role in the link |
|---|---|
| `id` (`Id`) | the row the Registry is written with (`SaveEntity … Parcel Id`) |
| `suid` (`SuID`) | the property's Registry id, e.g. `PLT00021299`; becomes `LRSID` on the Cadastre side |
| `refnum` (`Refnum`) | the file number, e.g. `PL58483`; becomes `PropertyNumber` |
| `upin` (`Upin`) | **the link itself**: the parcel's UPIN. Empty = not linked |
| `spatial_date1` (`SpatialDate1`) | the link date (Registry clock); becomes `LinkageDate` |

### 1.2 Cadastre half (.11, `cadastre.parcel_attribute`; Aumentum's `ParcelAttributeTable`)

One record per parcel (UPIN). The current record is the one with `status = '0'` (or empty).

| Field | Value when linked | Value when unlinked |
|---|---|---|
| `lrs_id` (`LRSID`) | the property's `suid` | empty |
| `linkage_status` (`LinkageStatus`) | `1` | `0` |
| `linkage_date` (`LinkageDate`) | the Registry's `spatial_date1` | empty |
| `property_number` (`PropertyNumber`) | the Registry's `refnum` | kept |
| `Plot` / `Block` | the literal texts `plotNumber` / `blockNumber`, as Aumentum wrote them | — |

Which fields cross is not hard-coded: it comes from the Registry setting **`LinkageFields`**
(`upin:UPIN;LRSID:suid,PropertyNumber:refnum,Plot:plotNumber,Block:blockNumber`), read live by the server.

### 1.3 Supporting records on .11

| Table | What it holds |
|---|---|
| `cadastre.parcel` | the parcel shapes; the linked UPIN must have a live shape (`status = 'posted'`) |
| `cadastre.registry_property` | the server's copy of the Registry's links (`su_id`, `registry_id`, `upin`, `refnum`, `seen_at`), refreshed by the sync |
| `cadastre.audit_log` | `registry_link_made`, `registry_link_failed`, `registry_unlink_made` and the sync's link events |

## 2. How links are made today

| Path | Who | What happens | Setting |
|---|---|---|---|
| **On commit** (normal path) | digitiser commits the file's job | after the commit, the server links each new parcel to the property of the job's transaction (`link_after_commit`): Registry half first (`SaveEntity`: `Upin`, `SpatialDate1`), then the Cadastre half and `registry_property`, audited. A failure is recorded as `registry_link_failed` and listed under link problems; the commit stands. A correction keeps the link it has | `CADASTRE_REGISTRY_WRITE=1`, `CADASTRE_REGISTRY_LINK_ON_COMMIT` (on unless `0`) |
| **Link the job now** | officer, from the job | the same as on commit, for a commit made before linking on commit or one that failed (`POST /api/v1/wf/jobs/{id}/registry/link`) | as above |
| **Registry map OK** | Registry admin, Properties page → map → select parcel → OK | the Cadastre half is written at once (`UpdateCadastralData`); the Registry half when the officer Suspends or completes the stage, or at once with the setting | `CADASTRE_REGISTRY_LINK_ON_MAP_OK=1` |
| **Sync** | the server, unattended | every 60 s reads new links from the Registry and writes the Cadastre half; every 15 min compares both sides and sets `LinkageStatus = 0` where the Registry no longer holds the UPIN | `CADASTRE_REGISTRY_POLL_SECS`, `CADASTRE_REGISTRY_RECONCILE_SECS` |
| Link / unlink from the Cadastre | — | exists (`POST /api/v1/registry/link`, `/unlink`) but **turned off**: "Linking is done by the Registry admin in the Registry, not in the Cadastre." | `CADASTRE_REGISTRY_CADASTRE_LINKING=1` to enable |

## 3. Rules a link must obey

These are already enforced by `link_parcel` / `unlink` in `crates/cadastre-server/src/routes/registry.rs` and must
stay the only way the dashboard writes.

| # | Rule | Refusal shown |
|---|---|---|
| L1 | The parcel is live in the Cadastre (`posted`) | "… is not a posted parcel" |
| L2 | The transaction exists and is **Active**: not Withdrawn, Postponed, Completed, Rejected (`CLOSED_STATUS_CODES`), not a past `P-` transaction | the Registry's reason |
| L3 | The property belongs to that transaction | "… is not a property of …" |
| L4 | The property holds no **other** UPIN | "The Registry property … is already linked to …" |
| L5 | The parcel is not linked to another property | "The parcel … is already linked to the Registry property …" |
| L6 | No other current property holds this UPIN | "… is already held by the Registry property …" |
| L7 | The link date is the **Registry's** clock (`clock_offset_secs`), as Map → Connect stamps it | — |
| L8 | Registry half written first, then the Cadastre half and audit in one transaction | — |
| U1 | Unlink: the parcel is linked; the property's transaction is Active (L2) | "… should be linked to unlink it" |
| W1 | Writing to the Registry is allowed on this server | "writing to the Registry is turned off (CADASTRE_REGISTRY_WRITE)" |

## 4. What the server already provides

| Endpoint | Use in the dashboard |
|---|---|
| `GET /api/v1/registry/find?q=` | find a file by `PL…` or `PLS…`, live from the Registry, with the Cadastre job serving it |
| `GET /api/v1/registry/transactions/{number}` | the transaction, its status and its properties (to pick the property) |
| `GET /api/v1/registry/links` | links made in the Registry, newest first |
| `GET /api/v1/registry/link-problems` | UPIN on several properties, UPIN unknown here, parcel linked elsewhere, commit not linked |
| `GET /api/v1/registry/history?…` | the file's Registry stages and this Cadastre's events |
| `GET /api/v1/registry/parcels/{upin}/events` | a parcel's link history |
| `GET /api/v1/registry/status` | whether the Registry can be reached (to disable writes when it cannot) |
| `POST /api/v1/registry/sync`, `/reconcile` | refresh the server's copy now |
| `POST /api/v1/registry/link` `{transaction_number, su_id, upin}` | link (rules L1–L8) |
| `POST /api/v1/registry/unlink` `{upin}` | unlink (U1) |
| `POST /api/v1/wf/jobs/{id}/registry/link` | link a job's committed parcels now |
| `GET /api/v1/parcels/duplicates` | plots stored twice (same shape under several UPINs) |

## 5. The queries the dashboard replaces

| Manual step today | Dashboard |
|---|---|
| SSMS on .5: `SELECT id, suid, refnum, upin, spatial_date1, end_lifespan_version FROM LRSAdmin.lr_spatial_unit WHERE refnum = 'PL…'` | Registry column of the link card (§6.2) |
| psql on .11: `SELECT upin, lrs_id, linkage_status, linkage_date, property_number FROM cadastre.parcel_attribute WHERE property_number = 'PL…'` | Cadastre column of the link card |
| comparing the two by eye | the verdict (§7) |
| looking for a second UPIN under the same file | "stored twice" warning, with a link to Duplicate Parcels |
| `UPDATE` in either database to "fix" a link | never: Link / Relink / Unlink actions through the server (§6.3) |

## 6. The dashboard

A new **Linking** page in the Cadastre web app (next to Find file / Completed), for users with the linking
permission (§8). Read-only for everyone else.

### 6.1 Find

One search box: file number (`PL58483`), transaction (`PLS000132219`) or UPIN (`PL000000011042`). Results list the
matching files with their verdict badge; one click opens the link card.

### 6.2 Link card (one file)

```
PL58483 · transaction PLS000…  (Active)                           [Re-check now]
┌────────────── Registry (.5) ──────────────┬────────────── Cadastre (.11) ─────────────┐
│ Property  PLT00021299 (current version)   │ UPIN      PL000000011042  (live, 1177.66 m²)│
│ UPIN      PL000000011042                  │ LRSID     PLT00021299                       │
│ Linked    2022-02-28                      │ Status    1 (linked)   since 2022-02-28     │
└───────────────────────────────────────────┴─────────────────────────────────────────────┘
✔ LINKED — both sides agree
⚠ The plot looks stored twice: PL000000020828 (1177.66 m², not linked) has the same area.
   [Open in Duplicate Parcels]
History: linked 28 Feb 2022 (Registry map) · corrected … · …              [Link] [Relink] [Unlink]
```

* Registry column: the current property row; earlier versions folded under "history versions".
* When the Registry cannot be reached, the Registry column comes from `registry_property` and says so
  ("from the server's copy, refreshed 11:50"); the write buttons are disabled.
* Every other live UPIN under the same file is listed, with area and link state.

### 6.3 Actions

Each action opens a confirmation that shows **exactly what will be written on each side**, asks for a reason
(required, recorded), and runs through the existing rules (§3). After it, the card re-reads both sides.

| Action | When offered | Does |
|---|---|---|
| **Link** | the property holds no UPIN, or the parcel is unlinked | pick the UPIN (the file's live parcels; default the job's committed one) and the property (the transaction's properties; default the one whose `refnum` is the file) → `POST /registry/link` |
| **Relink** | linked to the wrong UPIN (e.g. the old one of a plot digitised twice) | unlink the old UPIN, then link the new one, as one confirmed action; if the link step is refused, the unlink is undone and both refusals shown |
| **Unlink** | linked, transaction Active | `POST /registry/unlink` |
| **Link job's commit now** | a commit that was not linked (`registry_link_failed`) | `POST /wf/jobs/{id}/registry/link` |
| **Re-check now** | always | `POST /registry/sync` for this file, then re-read |
| **Retire the twin** | stored twice, the twin unlinked | opens the retirement for that UPIN (a mutation job), never deletes |

### 6.4 Problems list

A second tab listing every file needing attention, from `link-problems` plus the checks of §7, each row opening the
link card: Registry holds a UPIN the Cadastre does not show as linked; Cadastre linked but Registry empty; LRSID ≠
suid; several current properties with one file number; stored twice; commit not linked; link date missing.
Filterable by kind and date, exportable as CSV.

## 7. Verdict logic

Port of `scripts/check-file-link.sh` (section 6 of its output), computed server-side for one file:

1. `R` = current Registry rows for the file (`end_lifespan_version IS NULL`); when the Registry cannot be read,
   the rows of `registry_property` with that `refnum` (marked as from the copy).
2. No `R` → **NOT IN REGISTRY** (or "not in the server's copy: likely not linked" when read from the copy).
3. More than one `R` → **WARNING: several current properties carry this file number**.
4. For each `R`: `R.upin` empty → **NOT LINKED**. Else `C` = the current `parcel_attribute` of `R.upin`:
   * no `C` → "no attribute record for the UPIN on .11";
   * `C.lrs_id ≠ R.suid` → "LRSID differs";
   * `C.linkage_status ≠ 1` → "LinkageStatus is not 1";
   * `C.property_number ≠ file` → "PropertyNumber differs";
   * `R.spatial_date1` empty (direct read only) → "Registry link date empty";
   * no live shape for `R.upin` → "no live shape".
   None of these → **LINKED, both sides agree**; else **MISMATCH** with the list.
5. Live UPINs under the file (`parcel_attribute.property_number = file`, current, with a posted shape): two or more
   of the same area → **STORED TWICE**; different areas → a note.

Proposed endpoint: `GET /api/v1/registry/link-status?file=PL58483` (also `?upin=`, `?transaction=`) returning
`{file, source: "registry"|"copy", copy_seen_at, registry: [...], cadastre: [...], live_parcels: [...],
verdict: "linked"|"not_linked"|"mismatch"|"not_in_registry", problems: [...], warnings: [...], history: [...]}`.
Read-only, SELECTs only, READ UNCOMMITTED on the Registry.

## 8. Permissions and audit

* A new role **`registry_linker`** (Keycloak / local auth) for the actions; `admin` has it implicitly. Reading the
  dashboard needs only a sign-in.
* Every action records in `cadastre.audit_log`: actor, file, UPIN, property, transaction, reason, what was written
  on each side, and the Registry's answer. Refusals are recorded too (`registry_link_refused`).
* The Registry's own record is unchanged: the property's `upin` / `spatial_date1` change through `SaveEntity` as
  Map → Connect would, so Registry reports keep working.

## 9. Failure handling

| Situation | Behaviour |
|---|---|
| Registry unreachable (.5 down, licence seats full) | card read from the copy, writes disabled, banner with the reason (`/registry/status`) |
| Registry half written, Cadastre half failed | the next sync writes the Cadastre half from the Registry (§2 Sync); the card shows "Registry linked, Cadastre pending" until then; audited as partial |
| Transaction not Active | action refused with the Registry's status; the card says which transaction would have to be reopened |
| Two officers act on one file at once | the second sees the rule refusal (L4–L6) and the refreshed card |

## 10. Decisions needed from PLAGIS before building

1. **Who links.** Policy today is that the Registry admin links in the Registry (Cadastre linking is off). Enabling
   the dashboard's actions means setting `CADASTRE_REGISTRY_CADASTRE_LINKING=1` and naming who gets
   `registry_linker`. A read-only dashboard can ship first without this decision.
2. **Closed transactions.** Aumentum refuses links on Completed transactions (L2). Old files linked wrongly under a
   completed transaction can then only be fixed in the Registry. Keep the rule, or allow an admin-only override
   with a second approver?
3. **Retiring twins.** Whether the dashboard may start the retirement of an unlinked twin directly, or only point to
   Duplicate Parcels.

## 11. Build steps

| Step | Work | Done when |
|---|---|---|
| D1 | `GET /api/v1/registry/link-status` (§7), with unit tests on the verdict (linked, not linked, mismatch each way, several current rows, stored twice, copy fallback) | the endpoint matches `check-file-link.sh` on PL58483, PL65162, PL43139 |
| D2 | Linking page: Find + link card + problems tab, read-only | officers stop using SSMS for link checks |
| D3 | Reason field on `link` / `unlink`; `registry_link_refused` audit; `registry_linker` role check | actions audited with reasons |
| D4 | Actions on the card (Link, Unlink, Link job's commit now, Re-check) behind the role and the setting | a link made from the dashboard reads back LINKED |
| D5 | Relink (unlink + link with undo); Retire the twin | PL58483's twin resolved from the dashboard |
| D6 | Integration tests against the fake Registry (`tests/integration.rs`, `fake.bodies("SaveEntity")`) for each action and refusal | CI green |

## 12. Worked examples (from .11, 3 Dec 2026)

| File | Registry | Cadastre | Verdict |
|---|---|---|---|
| PL65162 | `PLT00039479` holds `PL000000020339` | `PL000000020339`: LRSID `PLT00039479`, status 1 since 3 Feb 2026; corrected 27 Nov (old shape superseded) | LINKED |
| PL58483 | `PLT00021299` holds `PL000000011042` | `PL000000011042`: LRSID `PLT00021299`, status 1 since 28 Feb 2022; **`PL000000020828` also live, same area 1177.66 m², not linked** | LINKED, STORED TWICE → retire `PL000000020828` |
