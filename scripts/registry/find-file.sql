/* ============================================================================
   Find a Registry file (property number, e.g. PL49689) everywhere it can be.

   READ ONLY. Run in SSMS on 10.10.10.5, database LRS43. Change @file below.
   Each numbered result grid answers one question; an empty grid means "no".
     1. The property (lr_launit): every version. Current = end_lifespan_version empty.
     2. Its land record (lr_spatial_unit): UPIN, link date (spatial_date1), status.
     3. Every transaction on the file, with its stage now and who holds it.
     4. Payments booked against the file number.
     5. Mentions elsewhere: old file numbers, document references.
   ============================================================================ */
USE LRS43;
SET NOCOUNT ON;
/* READ UNCOMMITTED: never blocks the Registry */
SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED;

DECLARE @file nvarchar(60) = N'PL49689';

/* 1. The property, every version. */
SELECT id, unit_uid, old_property_id, name, reg_date, volumefolio,
       version, begin_lifespan_version, end_lifespan_version, transaction_cancel, archive_date
FROM LRSAdmin.lr_launit
WHERE unit_uid = @file
ORDER BY id;

/* 2. Its land record (the Registry side of the Cadastre link). */
SELECT id, suid, refnum, upin, CONVERT(varchar(19), spatial_date1, 120) AS link_date, status,
       plan_number, block_number, lot_number, area, end_lifespan_version, transaction_cancel
FROM LRSAdmin.lr_spatial_unit
WHERE refnum = @file
ORDER BY id;

/* 3. Every transaction on the file, oldest first, with the open task (stage) and its holder. */
SELECT t.id AS transaction_id, t.transaction_number, t.transaction_type, t.transaction_status,
       CONVERT(varchar(19), t.create_date, 120)   AS created,
       CONVERT(varchar(19), t.complete_date, 120) AS completed,
       ph.task_name AS last_stage, ph.actor AS last_actor,
       CONVERT(varchar(19), ph.task_create, 120) AS stage_since,
       CONVERT(varchar(19), ph.task_complete, 120) AS stage_done
FROM LRSAdmin.lr_launit u
JOIN LRSAdmin.lr_transaction_launit tl ON tl.launit_id = u.id
JOIN LRSAdmin.lr_transaction t ON t.id = tl.transaction_id
OUTER APPLY (SELECT TOP 1 task_name, actor, task_create, task_complete
             FROM LRSAdmin.lr_process_history h
             WHERE h.transaction_id = t.id
             ORDER BY h.task_create DESC, h.id DESC) ph
WHERE u.unit_uid = @file
GROUP BY t.id, t.transaction_number, t.transaction_type, t.transaction_status, t.create_date,
         t.complete_date, ph.task_name, ph.actor, ph.task_create, ph.task_complete
ORDER BY t.create_date;

/* 4. Payments booked against the file number. */
SELECT TOP 50 *
FROM LRSAdmin.lr_payment_transaction
WHERE property_number = @file;

/* 5. Mentions elsewhere: as an old file number, or in document references. */
SELECT 'lr_launit.old_property_id' AS found_in, CAST(id AS nvarchar(30)) AS row_id, unit_uid AS detail
FROM LRSAdmin.lr_launit WHERE old_property_id = @file
UNION ALL
SELECT 'lr_transaction.old_property_id', transaction_number, CAST(id AS nvarchar(30))
FROM LRSAdmin.lr_transaction WHERE old_property_id = @file
UNION ALL
SELECT 'lr_source_document', CAST(id AS nvarchar(30)), document_number
FROM LRSAdmin.lr_source_document WHERE ref_number = @file OR document_number = @file OR property_file_page = @file
UNION ALL
SELECT 'lr_tempcounter.value_text (number issued)', CAST(transaction_id AS nvarchar(30)), ref_number
FROM LRSAdmin.lr_tempcounter WHERE value_text = @file;
