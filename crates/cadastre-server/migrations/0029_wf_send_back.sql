-- Send-back between units, S1 (docs/send-back-between-units.md). A unit returns a job to a task
-- of another unit with a reason; it comes back along the normal workflow to the task that sent it.

-- Which unit does a task. Aumentum's task permissions are "everyone" on production, so they do not
-- say; this is the Cadastre's own map, seeded for Deed Plan Creationv2 and edited by PLAGIS.
CREATE TABLE IF NOT EXISTS cadastre.wf_task_unit (
    task_id integer PRIMARY KEY REFERENCES cadastre.wf_task (id) ON DELETE CASCADE,
    unit    text NOT NULL
);
INSERT INTO cadastre.wf_task_unit (task_id, unit)
SELECT v.id, v.unit FROM (VALUES
    (10, 'Title Deed Plan'),   -- Search Cadastre for Parcels (to confirm: done by the plan officer on WF-16571)
    (12, 'Title Deed Plan'),   -- Generate Title Deed Plan
    (13, 'Digitising'),        -- Plot Parcel
    (14, 'Digitising'),        -- Review Plotted Parcel
    (9,  'Digitising')         -- Commit Parcel
) AS v (id, unit)
WHERE EXISTS (SELECT 1 FROM cadastre.wf_task t WHERE t.id = v.id)
ON CONFLICT (task_id) DO NOTHING;

-- Why a job is sent back. default_unit: where it goes unless the sender picks; the job's first
-- task of that unit. is_hold: a problem only the Registry can fix (holds come in S3).
CREATE TABLE IF NOT EXISTS cadastre.wf_return_reason (
    code         text PRIMARY KEY,
    label        text NOT NULL,
    default_unit text,
    is_hold      boolean NOT NULL DEFAULT false,
    active       boolean NOT NULL DEFAULT true,
    sort_order   integer NOT NULL DEFAULT 0
);
INSERT INTO cadastre.wf_return_reason (code, label, default_unit, is_hold, sort_order) VALUES
    ('shape_wrong',         'Parcel shape or position wrong',                                  'Digitising', false, 10),
    ('attributes_missing',  'Plot, block, plan number or other attributes wrong or missing',  'Digitising', false, 20),
    ('duplicate_parcel',    'The plot is digitised twice',                                     'Digitising', false, 30),
    ('survey_inconsistent', 'Beacons or survey data do not agree with the plan',              'Checking and Data Verification', false, 40),
    ('registry_link',       'The Registry file points at the wrong or a retired UPIN',        NULL, true, 50),
    ('file_number_wrong',   'The file number on the paper file does not exist',              NULL, true, 60),
    ('other',               'Other (say what in the note)',                                    NULL, false, 90)
ON CONFLICT (code) DO NOTHING;

-- Each send-back. Open until the job is back at from_task (fixed), or withdrawn; escalated when
-- the same job went back to the same task for the same reason too often (the job is on hold).
CREATE TABLE IF NOT EXISTS cadastre.wf_return (
    id              bigserial PRIMARY KEY,
    job_instance_id integer NOT NULL REFERENCES cadastre.wf_job_instance (id) ON DELETE CASCADE,
    from_task_id    integer NOT NULL REFERENCES cadastre.wf_task (id),
    from_sid        integer REFERENCES cadastre.principal (sid),
    from_label      text NOT NULL,                 -- the sender's login, as the audit log has it
    to_task_id      integer REFERENCES cadastre.wf_task (id),
    to_sid          integer REFERENCES cadastre.principal (sid),
    reason          text NOT NULL REFERENCES cadastre.wf_return_reason (code),
    note            text NOT NULL,
    upins           text[] NOT NULL DEFAULT '{}',
    spot            geometry(Point, 32632),
    was_status      smallint NOT NULL,             -- the job's status before (3: it was completed)
    status          text NOT NULL DEFAULT 'open' CHECK (status IN ('open', 'fixed', 'withdrawn', 'escalated', 'resumed')),
    created_at      timestamptz NOT NULL DEFAULT now(),
    resolved_at     timestamptz,
    resolved_by     text,
    resolution      text
);
CREATE UNIQUE INDEX IF NOT EXISTS wf_return_one_open ON cadastre.wf_return (job_instance_id) WHERE status = 'open';
CREATE INDEX IF NOT EXISTS wf_return_job_idx ON cadastre.wf_return (job_instance_id);
CREATE INDEX IF NOT EXISTS wf_return_status_idx ON cadastre.wf_return (status);

-- Per job type: destinations beyond the tasks the job has been through.
CREATE TABLE IF NOT EXISTS cadastre.wf_return_route (
    job_type_id  integer NOT NULL REFERENCES cadastre.wf_job_type (id) ON DELETE CASCADE,
    from_task_id integer NOT NULL REFERENCES cadastre.wf_task (id) ON DELETE CASCADE,
    to_task_id   integer NOT NULL REFERENCES cadastre.wf_task (id) ON DELETE CASCADE,
    PRIMARY KEY (job_type_id, from_task_id, to_task_id)
);

-- The task instance a send-back opened.
ALTER TABLE cadastre.wf_task_instance ADD COLUMN IF NOT EXISTS return_id bigint REFERENCES cadastre.wf_return (id) ON DELETE SET NULL;
