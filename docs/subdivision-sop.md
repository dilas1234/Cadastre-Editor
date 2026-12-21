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
- The **job area covers the existing parcel** (BP224). If it does not, grow it first: Create / Edit
  Job Area. (If it is too small, Subdivide will say so — grow it and try again.)

## Two ways in

**A. From the System Check.** When you Finish Sketch and the check fails with *Overlap with this
Cadastre: BP224*, the dialog shows a **`Subdivide BP224…`** button. Click it.

**B. Right-click the parcel.** Right-click BP224 on the map → **Subdivide (sell part)…**.

Either way you get the same confirmation; read it and click **OK**.

## What happens, and what you do

1. **BP224 is fetched as two draft copies.** Both start as a copy of BP224, stacked on the map.
   They will *replace* BP224 when the job is committed.
2. **Reshape each copy to its real boundary** with the Edit tool (Edit Corners / point list — type
   or paste the surveyed coordinates, as for any draft):
   - one copy → the **land kept** by the seller (the remainder);
   - the other copy → the **land sold** (PL69097's surveyed boundary).
   - The two parts must **cover BP224 with no overlap and no gap** between them.
3. **Choose which part keeps BP224's UPIN.** In the **Mutations** panel the subdivision lists its
   parts (with their areas, so you can tell them apart after reshaping). Set the part that keeps
   **BP224** to the **land kept** by the seller. That part keeps BP224's number *and its Registry
   link*. By default the first part is set to keep it — change it if the other part is the remainder.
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
| *outside the job area* / *create the job area* | Grow the job area to cover BP224 (Create / Edit Job Area), then Subdivide again. |
| *BP224 is already being mutated in …* | Another job already has a pending split/merge on BP224. Finish or cancel that first. |
| Parts still overlap at commit | Reshape the two drafts so they meet along the sale boundary with no overlap and no gap. |
| It was not really a subdivision (wrong spot) | Cancel the subdivision in the Mutations panel and re-digitise in the correct place. |

## In one line

Right-click the existing parcel → **Subdivide (sell part)** → reshape the two copies (kept vs sold) →
keep the UPIN on the part kept → **Commit**. The old parcel is retired, the remainder keeps its
number and title, and the sold plot becomes its own parcel — with no double registration.
