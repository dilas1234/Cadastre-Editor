# Subdividing a parcel when part of the land is sold (officer SOP)

When an owner sells **part** of an existing parcel, the sold plot is **not new land** — it is
carved out of a parcel that already exists (and usually already has a title). Digitising it as a
new parcel makes it overlap the existing one, and the system check stops the commit, because two
parcels/titles would then cover the same land.

The right action is a **subdivision**: the existing parcel is split into the part kept and the part
sold, so nothing is registered twice.

*Worked example used below: **BP224** is the existing parcel; its owner sold a part, now digitised
as **PL69097**.*

---

## When to use this

Use Subdivide whenever the new plot sits on an existing parcel in this Cadastre — i.e. the **Overlap
with this Cadastre** check fails and names that parcel. Do **not** override the overlap or turn on
Allow Overlap: that would double-register the land.

## Before you start

- You are **working on the job** for the sale (Workflow panel → Work On This Job).
- Have the **surveyed coordinates of the plot sold** (PL69097). The coordinates of the remainder
  are needed only if it was re-surveyed too. The job area does not need to cover BP224 (or even
  exist) beforehand: Subdivide creates or grows it to fit.

## Two ways in

**A. From the System Check.** When you Finish Sketch and the check fails with *Overlap with this
Cadastre: BP224*, the dialog shows a **`Subdivide BP224…`** button. Click it. The land sold
comes filled in from your sketch, and the sketch is cleared once the subdivision is recorded.

**B. Right-click the parcel.** Right-click BP224 on the map → **Subdivide (sell part)…**.

Either way the **Subdivide Parcel** form opens.

## What happens, and what you do

1. **Enter the coordinates** in the form: easting and northing in metres (UTM 32N), one `E N` per
   line.
   - **Land sold**: key PL69097's surveyed corners (already filled in when you came from the
     System Check).
   - **Land kept**: **leave it empty** (the usual case). The land kept is worked out as **BP224
     minus the land sold**, so the two meet exactly along the sale boundary and together cover
     BP224. Thin slivers (narrower than 0.5 m, setting `editor.subdivide_sliver_m`) between the
     plot sold and BP224's old edge are left out, and the message says how much.
   - Key the land kept only if the remainder was re-surveyed too (**Fill in BP224's corners**
     puts its current corners in the box, to edit the ones that moved). Then the two parts **may
     not overlap**, and together they must **cover the parcel** (a small margin is allowed for
     re-surveyed corners).
2. Click **Subdivide.** Both parts are created as drafts of the job, the land kept is set to keep
   **BP224** (its UPIN and Registry link) by default, and the job area grows to cover BP224
   automatically — you do **not** need to resize it.
3. **Check the two drafts on the map** (they are zoomed to). To change which part keeps BP224, or to
   adjust a corner, use the **Mutations** panel (which part keeps the UPIN) and the Edit tool.
4. **Commit** the job (Commit Parcels…). On commit:
   - the old full **BP224 is retired** to history (it is kept, never reused);
   - the **remainder stays BP224** (same UPIN, same Registry link);
   - the **sold plot gets a new UPIN** (PL69097);
   - the split is recorded in each parcel's **lineage** (Parcel Lineage…);
   - the overlap check now passes — no land is counted twice.

## The Registry

- The **remainder keeping BP224** keeps its existing Registry link — nothing to re-link.
- The **new plot (PL69097)** follows the normal flow: the Registry admin links it to its property at
  **Raise Title Deed Plan**, as for any newly digitised parcel.

## If something stops you

| Message | What to do |
|---|---|
| *the land sold lies mostly outside BP224* | The coordinates are for another place, or you right-clicked the wrong parcel. Check both. |
| *the land sold reaches … m² beyond BP224* | The plot sold goes well past BP224's edge. Check the corners where it meets BP224's boundary. |
| *the land sold covers all of BP224* | Nothing is kept: the whole parcel changed hands. That is a transfer, not a subdivision. |
| *the land sold cuts BP224 into N separate pieces* | The plot sold runs across BP224, leaving pieces on both sides. Each piece is its own parcel: key the land kept as well, or ask for a split. |
| *the parts overlap each other …* | The land kept and the land sold overlap. Fix the coordinates so they meet along the sale boundary without overlapping, then Subdivide again. |
| *the parts leave … m² of the parcel uncovered* | A patch of the land is in neither part. Extend the land kept and/or the land sold so together they cover the whole parcel, then Subdivide again. |
| *the coordinates could not be read* | Each line must be `E N` — two numbers (easting then northing, metres). Remove beacon names and headers. |
| *BP224 is already being mutated in …* | Another job already has a pending split/merge on BP224. Finish or cancel that first. |
| It was not really a subdivision (wrong spot) | Cancel the subdivision in the Mutations panel and re-digitise in the correct place. |

## In one line

Right-click the existing parcel → **Subdivide (sell part)** → key the land sold (leave the land
kept empty) → **Subdivide** → **Commit**. The old parcel is retired, the remainder keeps its number
and title, and the sold plot becomes its own parcel — with no double registration and no overlap.
