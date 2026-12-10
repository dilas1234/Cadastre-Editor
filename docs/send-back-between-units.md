# Send-back between units

Status: **design, not built** (10 Dec 2026). To be confirmed with PLAGIS (see the end).

## The problem

Each unit works on a job in turn. When a unit finds that an earlier unit's work is wrong, it has no
way to hand the job back. Today it either:

- fixes the problem itself, outside its own remit. Example: the title deed plan unit re-drawing a
  parcel (PL36233, 10 Dec).
- asks in person or on WhatsApp. Nothing is recorded, the job stays on its desk, and no one can
  see why it is stuck.

The workflow has exactly one backward move: **Review (14) → Plot (13)** inside digitising. Nothing
goes back across units. On top of that, the title deed plan is drawn on a job that is already
**Completed**, so a problem found there cannot reach digitising at all without Correct.

## What a send-back is

A send-back is a backward move of the job to a task owned by another unit. It carries a
**reason**, it goes to that unit's queue, and when the fix is done it **comes back to the unit that
sent it**. Everyone can see that it was returned, why, by whom, and how long it took.

```
            send back: "Parcel shape wrong"  (reason, note, UPINs)
   ┌──────────────────────────────────────────────────────────────┐
   ▼                                                              │
Plot (13) ──► Review (14) ──► Commit (9) ──► Title Deed Plan (12) ─┘
 Digitising    Digitising      Digitising      Title deed plan unit
   │                                               ▲
   └──── fix, then the normal path back ───────────┘  (Review and Commit run again)
```

Rules:

1. **Who may send back:** anyone allowed to act on the job's current task (`wf_task_permission`,
   as Advance checks today).
2. **Where to:** a task the job has already been through (its `wf_task_instance` history) and that
   belongs to another unit. The rework edges already in the job type (14 → 13) stay as they are,
   because they are within one unit. A job type may also configure extra destinations, for
   example tasks the job never passed through, or the Registry desk (see "Holds" below).
3. **A reason is required:** chosen from a list, plus a free-text note. Optionally the sender also
   picks the UPINs or the spot on the map the reason refers to.
4. **Who receives it:** the person who last completed that task, if they are still in the unit;
   otherwise the task's default assignee, which is the unit's queue.
5. **The way back:** the receiving unit works the job forward along the **normal graph**, so the
   steps in between run again. A re-plotted parcel is reviewed and committed again before it
   reaches the title deed plan. The send-back ends when the job reaches the sending task again;
   the sender then sees "Returned to you: fixed" with the receiver's note.
6. **One open send-back per job.** A second unit cannot send the job back while a send-back is
   still open.
7. **Ping-pong guard:** when the same job is sent back to the same unit **for the same reason a
   third time**, it goes on hold for the supervisor instead (status 8, On hold).
8. **Completed jobs:** sending back a completed job (the title deed plan case) reopens it, the way
   Correct does (`reopen_at_commit`). When the target is the parcel itself, the send-back also
   starts the correction copy, so the digitiser opens the job straight into the fix.
9. **Withdraw:** the sender can withdraw a send-back until the receiver has started on it.

## Reasons

The list is seeded from the cases met so far. Each reason has a default destination, which
pre-selects the target in the dialog.

| code | Reason | Default destination | Case |
|---|---|---|---|
| `shape_wrong` | Parcel shape or position wrong | Digitising: Plot | |
| `attributes_missing` | Plot, block, plan number or other attributes wrong or missing | Digitising: Plot | |
| `duplicate_parcel` | The plot is digitised twice | Digitising: Plot (Correct, pull back) | PL36233 |
| `survey_inconsistent` | Beacons or survey data don't agree with the plan | Checking & Data Verification | |
| `registry_link` | The Registry file points at the wrong or a retired UPIN | **Hold: Registry desk** | PL36233 |
| `file_number_wrong` | The file number on the paper file doesn't exist | **Hold: Registry desk** | PL44037, PL37305, PL49689 |
| `other` | Other (the note is required) | chosen by the sender | |

The system check can suggest a reason. For example, a **Title on the land** failure suggests
`registry_link`, and a failed **Drop point** suggests `duplicate_parcel`. The dialog then opens with
that reason and its destination already filled in.

## Holds: problems outside the Cadastre

Some problems can only be fixed in the Registry (on .5): a wrong file number, or a Registry link
that points at the wrong UPIN. A job cannot be "sent" there as a Cadastre task. Instead it is put
**on hold for the Registry desk**:

- The job's status becomes 8 (On hold) with the reason. It leaves the unit's active queue and goes
  into a "Waiting for Registry" list that the Registry desk (or admin) can see.
- **It resumes automatically** when the Registry sync sees the property change. For a
  `registry_link` hold, the file's UPIN in `registry_property` changes. Someone can also resume it
  by hand with a note. Either way it goes back to the task that put it on hold.

## Data

Two new tables, plus a column on `wf_task_instance`.

```sql
-- The reasons (seeded as above; PLAGIS edits the list).
CREATE TABLE cadastre.wf_return_reason (
    code         text PRIMARY KEY,
    label        text NOT NULL,
    default_task integer REFERENCES cadastre.wf_task (id),  -- NULL: a hold, or chosen
    is_hold      boolean NOT NULL DEFAULT false,
    active       boolean NOT NULL DEFAULT true
);

-- Each send-back or hold, open until the job is back at from_task.
CREATE TABLE cadastre.wf_return (
    id              bigserial PRIMARY KEY,
    job_instance_id integer NOT NULL REFERENCES cadastre.wf_job_instance (id) ON DELETE CASCADE,
    from_task_id    integer NOT NULL REFERENCES cadastre.wf_task (id),
    from_sid        integer REFERENCES cadastre.principal (sid),   -- who sent it
    to_task_id      integer REFERENCES cadastre.wf_task (id),      -- NULL for a hold
    to_sid          integer REFERENCES cadastre.principal (sid),   -- assignee: person or unit
    reason          text NOT NULL REFERENCES cadastre.wf_return_reason (code),
    note            text NOT NULL,
    upins           text[] NOT NULL DEFAULT '{}',
    spot            geometry(Point, 32632),
    status          text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'fixed', 'withdrawn', 'escalated')),
    created_at      timestamptz NOT NULL DEFAULT now(),
    resolved_at     timestamptz,
    resolved_by     text,
    resolution      text
);
CREATE UNIQUE INDEX wf_return_one_open ON cadastre.wf_return (job_instance_id) WHERE status = 'open';

-- Optional per job type: destinations beyond the job's own history.
CREATE TABLE cadastre.wf_return_route (
    job_type_id  integer NOT NULL REFERENCES cadastre.wf_job_type (id) ON DELETE CASCADE,
    from_task_id integer NOT NULL REFERENCES cadastre.wf_task (id),
    to_task_id   integer NOT NULL REFERENCES cadastre.wf_task (id),
    PRIMARY KEY (job_type_id, from_task_id, to_task_id)
);

ALTER TABLE cadastre.wf_task_instance ADD COLUMN return_id bigint REFERENCES cadastre.wf_return (id);
```

Every change is also written to the audit log: `wf_sent_back`, `wf_return_fixed`,
`wf_return_withdrawn`, `wf_held`, `wf_resumed`.

## API

| | |
|---|---|
| `GET /api/v1/wf/jobs/{id}/return-targets` | Where this job can go back to: tasks with their unit names, plus holds, and the suggested reason from the latest system check |
| `POST /api/v1/wf/jobs/{id}/send-back` | `{to_task_id \| hold, reason, note, upins?, spot?}`: closes the current task instance (its comment gets the reason), opens the target task and assigns it, records the `wf_return`, and notifies the assignee (the existing UserTask mail) |
| `POST /api/v1/wf/returns/{rid}/withdraw` | Sender only, and only while the receiver hasn't started |
| `POST /api/v1/wf/jobs/{id}/resume` | Ends a hold by hand, with a note |
| `GET /api/v1/wf/returns?unit=&status=` | The queues: "Returned to us", "Sent back by us", "Waiting for Registry" |

The engine change lives in `wfengine`. The function `resolve_return` checks the target the same way
`resolve_advance` checks a forward move. On every advance, if the job has reached `from_task_id`
of its open return, the return becomes `fixed`.

## Screens

- **Job panel:** a **Send back…** button next to Advance. The dialog lists the reason (pre-filled
  from the system check), the destination (unit and task), a note, and optional parcels picked on
  the map.
- **Queues:** jobs returned to the unit show a red **Returned** badge with the reason and the
  sender's note at the top of the job. Jobs on hold show **Waiting for Registry**.
- **Sender's view:** the job stays visible to the sender as **With Digitising since 10 Dec: Parcel
  shape wrong** until it comes back.
- **Report:** send-backs per unit and per reason, and the average time to fix. This shows where the
  errors come from.

## Phases

| | | |
|---|---|---|
| S1 | Tables, engine, API, audit, tests (within one job, including reopening a completed job) | server |
| S2 | Send back… dialog, badges, queues, notifications | editor + web |
| S3 | Holds for the Registry desk, resumed automatically by the Registry sync | server |
| S4 | Across jobs: Digitising back to Checking & Data Verification (a separate VER job); the report | both |

## To confirm with PLAGIS

1. **The units and their tasks on .11.** The list comes from `wf_task_permission`; units are
   `principal` groups. Does any task belong to more than one unit?
2. **Who receives a send-back:** the person who did the task last (proposed), or always the unit's
   queue?
3. **Confirmation on return:** when a fixed job comes back, does the sender have to accept it
   (with the option to send it back again), or does it simply continue (proposed)?
4. **The reasons list and the ping-pong limit** (3 times, proposed).
5. **The Registry desk:** who it is in the Users & Units list, and whether they should see the
   "Waiting for Registry" list in the Cadastre web app.
