/* ============================================================================
   Rename a Registry file number: the file the Registry just created for
   the applicant (e.g. PL69177) becomes PL69171, the number that was
   shown on screen and lost in the power cut of 20 Nov 2026.

   Run in SSMS on 10.10.10.5, database LRS43, ONLY after:
     1. a full backup of LRS43 has been taken today, after her file was created;
     2. her application has been completed in the Registry client, so the file
        exists with its new number;
     3. @old_number, @transaction and @applicant below are filled in from the
        client (@applicant: the applicant's surname, kept out of this repo).

   Safety:
     - Checks first and stops (THROW) if anything is not as expected.
     - Runs inside one transaction and ROLLS BACK by default, printing what it
       would change. Read the output; only then set @commit = 1 and run again.
     - Changes only rows that carry @old_number; nothing else is touched.
   Afterwards restart the Registry service (LRSAS) so its caches drop the old
   number, then open her file in the client and print a document to check.
   ============================================================================ */
USE LRS43;
SET NOCOUNT ON;
SET XACT_ABORT ON;   -- any error rolls the whole transaction back

DECLARE @old_number  nvarchar(50) = N'PL69177';       -- <== the number the Registry gave her file
DECLARE @new_number  nvarchar(50) = N'PL69171';       -- the lost number she should have
DECLARE @transaction nvarchar(50) = N'PLS000143694';  -- <== her application's transaction number
DECLARE @applicant   nvarchar(100) = N'%<surname>%';   -- <== the applicant's surname: it must be on that application
DECLARE @commit      bit = 0;                         -- 0 = dry run (roll back), 1 = make the change

/* ---------- 1. Checks (read only) ---------- */
IF @applicant LIKE N'%<surname>%'
    THROW 50000, 'Fill in @applicant with the applicant''s surname first.', 1;

DECLARE @txn_id numeric(19,0) = (SELECT id FROM LRSAdmin.lr_transaction WHERE transaction_number = @transaction);
IF @txn_id IS NULL
    THROW 50001, 'Transaction not found: check @transaction.', 1;

IF (SELECT COUNT(*) FROM LRSAdmin.lr_launit WHERE unit_uid = @old_number) <> 1
    THROW 50002, '@old_number is not exactly one file in lr_launit.', 1;

IF NOT EXISTS (SELECT 1 FROM LRSAdmin.lr_launit l
               JOIN LRSAdmin.lr_transaction_launit tl ON tl.launit_id = l.id
               WHERE l.unit_uid = @old_number AND tl.transaction_id = @txn_id)
    THROW 50003, '@old_number is not the file on @transaction.', 1;

IF NOT EXISTS (SELECT 1 FROM LRSAdmin.lr_party p
               LEFT JOIN LRSAdmin.lr_transaction_party tp ON tp.party_id = p.id
               LEFT JOIN LRSAdmin.lr_batch_party bp ON bp.party = p.id
               LEFT JOIN LRSAdmin.lr_transaction t ON t.batch = bp.batch
               WHERE p.name LIKE @applicant AND (tp.transaction_id = @txn_id OR t.id = @txn_id))
    THROW 50004, 'The applicant name is not on @transaction: wrong application?', 1;

IF EXISTS (SELECT 1 FROM LRSAdmin.lr_launit_lineage WHERE parent_uid = @old_number OR child_uid = @old_number)
    THROW 50005, '@old_number already has lineage (a parent or child file): not a fresh file, stop.', 1;

-- the new number must be unused everywhere a file number is stored
IF EXISTS (SELECT 1 FROM LRSAdmin.lr_launit WHERE unit_uid = @new_number)
OR EXISTS (SELECT 1 FROM LRSAdmin.lr_spatial_unit WHERE refnum = @new_number)
OR EXISTS (SELECT 1 FROM LRSAdmin.lr_payment_transaction WHERE property_number = @new_number)
OR EXISTS (SELECT 1 FROM LRSAdmin.lr_tempcounter WHERE value_text = @new_number)
OR EXISTS (SELECT 1 FROM LRSAdmin.lr_launit_lineage WHERE parent_uid = @new_number OR child_uid = @new_number)
OR EXISTS (SELECT 1 FROM LRSAdmin.lr_party WHERE ',' + REPLACE(unit_uid, ' ', '') + ',' LIKE '%,' + @new_number + ',%')
OR EXISTS (SELECT 1 FROM LRSAdmin.lr_transaction
           WHERE ',' + REPLACE(ISNULL(target_property_ids, ''), ' ', '') + ',' LIKE '%,' + @new_number + ',%'
              OR ',' + REPLACE(ISNULL(source_property_ids, ''), ' ', '') + ',' LIKE '%,' + @new_number + ',%')
OR EXISTS (SELECT 1 FROM LRSAdmin.lr_mc_job WHERE job_name = N'Job-' + @new_number)
    THROW 50006, '@new_number is already used somewhere: stop.', 1;

PRINT 'Checks passed: ' + @old_number + ' on ' + @transaction + ' -> ' + @new_number;

/* ---------- 2. Before: every row carrying the old number ---------- */
SELECT 'lr_launit' AS tbl, CAST(id AS nvarchar(30)) AS id, unit_uid AS value FROM LRSAdmin.lr_launit WHERE unit_uid = @old_number
UNION ALL SELECT 'lr_spatial_unit', CAST(id AS nvarchar(30)), refnum FROM LRSAdmin.lr_spatial_unit WHERE refnum = @old_number
UNION ALL SELECT 'lr_transaction', transaction_number, ISNULL(target_property_ids, '') + ' | ' + ISNULL(source_property_ids, '')
          FROM LRSAdmin.lr_transaction
          WHERE ',' + REPLACE(ISNULL(target_property_ids, ''), ' ', '') + ',' LIKE '%,' + @old_number + ',%'
             OR ',' + REPLACE(ISNULL(source_property_ids, ''), ' ', '') + ',' LIKE '%,' + @old_number + ',%'
UNION ALL SELECT 'lr_payment_transaction', CAST(id AS nvarchar(30)), property_number FROM LRSAdmin.lr_payment_transaction WHERE property_number = @old_number
UNION ALL SELECT 'lr_tempcounter', CAST(Id AS nvarchar(30)), value_text FROM LRSAdmin.lr_tempcounter WHERE value_text = @old_number
UNION ALL SELECT 'lr_party', CAST(id AS nvarchar(30)), unit_uid FROM LRSAdmin.lr_party
          WHERE ',' + REPLACE(unit_uid, ' ', '') + ',' LIKE '%,' + @old_number + ',%'
UNION ALL SELECT 'lr_mc_job', CAST(id AS nvarchar(30)), job_name FROM LRSAdmin.lr_mc_job WHERE job_name = N'Job-' + @old_number;

-- Alfresco copy of the transaction's property list (lrs:targetRids / lrs:sourceRids)
SELECT np.node_id, q.local_name, np.string_value
FROM LRSAdmin.alf_node_properties np
JOIN LRSAdmin.alf_qname q ON q.id = np.qname_id
WHERE q.local_name IN ('targetRids', 'sourceRids')
  AND ',' + REPLACE(ISNULL(np.string_value, ''), ' ', '') + ',' LIKE '%,' + @old_number + ',%';

/* ---------- 3. The change ---------- */
BEGIN TRANSACTION;

UPDATE LRSAdmin.lr_launit SET unit_uid = @new_number WHERE unit_uid = @old_number;
PRINT CONCAT('lr_launit: ', @@ROWCOUNT);

UPDATE LRSAdmin.lr_spatial_unit SET refnum = @new_number WHERE refnum = @old_number;
PRINT CONCAT('lr_spatial_unit: ', @@ROWCOUNT);

-- comma lists: replace the whole item only (PL69177 never matches inside PL691770)
UPDATE LRSAdmin.lr_transaction
SET target_property_ids = CASE WHEN target_property_ids IS NULL THEN NULL ELSE
        SUBSTRING(REPLACE(',' + REPLACE(target_property_ids, ' ', '') + ',', ',' + @old_number + ',', ',' + @new_number + ','),
                  2, LEN(REPLACE(target_property_ids, ' ', '')) + LEN(@new_number) - LEN(@old_number)) END,
    source_property_ids = CASE WHEN source_property_ids IS NULL THEN NULL ELSE
        SUBSTRING(REPLACE(',' + REPLACE(source_property_ids, ' ', '') + ',', ',' + @old_number + ',', ',' + @new_number + ','),
                  2, LEN(REPLACE(source_property_ids, ' ', '')) + LEN(@new_number) - LEN(@old_number)) END
WHERE ',' + REPLACE(ISNULL(target_property_ids, ''), ' ', '') + ',' LIKE '%,' + @old_number + ',%'
   OR ',' + REPLACE(ISNULL(source_property_ids, ''), ' ', '') + ',' LIKE '%,' + @old_number + ',%';
PRINT CONCAT('lr_transaction property lists: ', @@ROWCOUNT);

UPDATE LRSAdmin.lr_payment_transaction SET property_number = @new_number WHERE property_number = @old_number;
PRINT CONCAT('lr_payment_transaction: ', @@ROWCOUNT);

UPDATE LRSAdmin.lr_tempcounter SET value_text = @new_number WHERE value_text = @old_number;
PRINT CONCAT('lr_tempcounter: ', @@ROWCOUNT);

UPDATE LRSAdmin.lr_party
SET unit_uid = SUBSTRING(REPLACE(',' + REPLACE(unit_uid, ' ', '') + ',', ',' + @old_number + ',', ',' + @new_number + ','),
                         2, LEN(REPLACE(unit_uid, ' ', '')) + LEN(@new_number) - LEN(@old_number))
WHERE ',' + REPLACE(unit_uid, ' ', '') + ',' LIKE '%,' + @old_number + ',%';
PRINT CONCAT('lr_party: ', @@ROWCOUNT);

UPDATE LRSAdmin.lr_mc_job SET job_name = N'Job-' + @new_number WHERE job_name = N'Job-' + @old_number;
PRINT CONCAT('lr_mc_job: ', @@ROWCOUNT);

UPDATE np
SET string_value = SUBSTRING(REPLACE(',' + REPLACE(np.string_value, ' ', '') + ',', ',' + @old_number + ',', ',' + @new_number + ','),
                             2, LEN(REPLACE(np.string_value, ' ', '')) + LEN(@new_number) - LEN(@old_number))
FROM LRSAdmin.alf_node_properties np
JOIN LRSAdmin.alf_qname q ON q.id = np.qname_id
WHERE q.local_name IN ('targetRids', 'sourceRids')
  AND ',' + REPLACE(ISNULL(np.string_value, ''), ' ', '') + ',' LIKE '%,' + @old_number + ',%';
PRINT CONCAT('alf_node_properties (targetRids/sourceRids): ', @@ROWCOUNT);

/* ---------- 4. After: the old number must be gone, the new one in place ---------- */
SELECT 'old number still present (must be 0)' AS chk,
       (SELECT COUNT(*) FROM LRSAdmin.lr_launit WHERE unit_uid = @old_number)
     + (SELECT COUNT(*) FROM LRSAdmin.lr_spatial_unit WHERE refnum = @old_number)
     + (SELECT COUNT(*) FROM LRSAdmin.lr_payment_transaction WHERE property_number = @old_number) AS n
UNION ALL
SELECT 'new number on her application (must be 1)',
       (SELECT COUNT(*) FROM LRSAdmin.lr_launit l
        JOIN LRSAdmin.lr_transaction_launit tl ON tl.launit_id = l.id
        WHERE l.unit_uid = @new_number AND tl.transaction_id = @txn_id);

IF @commit = 1
BEGIN
    COMMIT TRANSACTION;
    PRINT 'COMMITTED: ' + @old_number + ' is now ' + @new_number + '. Restart LRSAS, then check the file in the client.';
END
ELSE
BEGIN
    ROLLBACK TRANSACTION;
    PRINT 'DRY RUN: nothing was changed. Review the output, then set @commit = 1 and run again.';
END
