/* ============================================================================
   Find Registry files (PL...) by applicant / owner name.

   READ ONLY. Run in SSMS on 10.10.10.5, database LRS43, in a New Query window
   (title "SQLQuery1.sql - REGISTRY.LRS43", with Results and Messages tabs).
   SQL Server 2012: no CONCAT_WS / STRING_AGG.

   Set @word1 (and optionally @word2) below: parts of the name, any order.
   Every word must appear somewhere in the party's name (surname, first name,
   other names or organisation). Use short distinctive parts: 'ADEBAYO', not
   'ALHAJI ADEBAYO OLUWASEUN'; spellings vary, so start with the surname.

   Result grids:
     1. Matching people / organisations (spelling variants), how often each occurs.
     2. Files and transactions they are on, newest first. found_via says how:
          owner/right  : holds a right (title) on the file   (lr_rrr)
          transaction  : party on a transaction              (lr_transaction_party)
          application  : applicant on the lodgement          (lr_batch_party)
        file_number empty = the transaction has no property yet (unnumbered
        application); look at target_ids / source_ids and the transaction stage.
   ============================================================================ */
USE LRS43;
SET NOCOUNT ON;
SET TRANSACTION ISOLATION LEVEL READ UNCOMMITTED;

DECLARE @word1 nvarchar(100) = N'SURNAME';
DECLARE @word2 nvarchar(100) = N'';         /* optional second word, '' = ignore */

IF OBJECT_ID('tempdb..#hit') IS NOT NULL DROP TABLE #hit;
IF OBJECT_ID('tempdb..#row') IS NOT NULL DROP TABLE #row;

/* Parties whose name contains the words. */
SELECT p.id AS party_id,
       LTRIM(RTRIM(COALESCE(NULLIF(LTRIM(RTRIM(CONCAT(p.name, ' ', p.name2))), ''),
                            NULLIF(LTRIM(RTRIM(CONCAT(i.last_name, ' ', i.first_name, ' ', i.second_name))), ''),
                            c.name))) AS party_name,
       d.label AS role
INTO #hit
FROM LRSAdmin.lr_party p
LEFT JOIN LRSAdmin.lr_individual i ON i.id = p.person
LEFT JOIN LRSAdmin.lr_corporation c ON c.id = p.person
LEFT JOIN LRSAdmin.lr_dictionary d ON d.Id = p.party_role_type
CROSS APPLY (SELECT UPPER(CONCAT(p.name, ' ', p.name2, ' ', i.last_name, ' ', i.first_name, ' ',
                                 i.second_name, ' ', c.name)) AS txt) n
WHERE n.txt LIKE N'%' + UPPER(@word1) + N'%'
  AND (@word2 = N'' OR n.txt LIKE N'%' + UPPER(@word2) + N'%');

/* 1. Who matched. */
SELECT TOP 100 party_name, role, COUNT(*) AS times
FROM #hit
GROUP BY party_name, role
ORDER BY times DESC, party_name;

/* Everything those parties are attached to. */
CREATE TABLE #row (found_via varchar(20), party_name nvarchar(500), role nvarchar(254),
                   launit_id numeric(19,0), transaction_id numeric(19,0));

INSERT INTO #row
SELECT 'owner/right', h.party_name, h.role, r.la_unit, t.id
FROM #hit h
JOIN LRSAdmin.lr_rrr r ON r.party = h.party_id
LEFT JOIN LRSAdmin.lr_transaction t ON t.transaction_number = r.transaction_source;

INSERT INTO #row
SELECT 'transaction', h.party_name, h.role, tl.launit_id, tp.transaction_id
FROM #hit h
JOIN LRSAdmin.lr_transaction_party tp ON tp.party_id = h.party_id
LEFT JOIN LRSAdmin.lr_transaction_launit tl ON tl.transaction_id = tp.transaction_id;

INSERT INTO #row
SELECT 'application', h.party_name, h.role, tl.launit_id, t.id
FROM #hit h
JOIN LRSAdmin.lr_batch_party bp ON bp.party = h.party_id
JOIN LRSAdmin.lr_transaction t ON t.batch = bp.batch
LEFT JOIN LRSAdmin.lr_transaction_launit tl ON tl.transaction_id = t.id;

/* 2. Files and transactions, newest first. */
SELECT DISTINCT TOP 300
       u.unit_uid AS file_number,
       CASE WHEN u.id IS NULL THEN '' WHEN u.end_lifespan_version IS NULL THEN 'current' ELSE 'old version' END AS file_state,
       x.party_name, x.role, x.found_via,
       t.transaction_number, m.label AS transaction_type, s.label AS transaction_status,
       CONVERT(varchar(10), t.create_date, 120) AS created,
       CONVERT(varchar(10), t.complete_date, 120) AS completed,
       su.upin, su.plan_number, su.block_number, su.lot_number,
       t.target_property_ids AS target_ids, t.source_property_ids AS source_ids,
       t.create_date
FROM #row x
LEFT JOIN LRSAdmin.lr_launit u ON u.id = x.launit_id
LEFT JOIN LRSAdmin.lr_transaction t ON t.id = x.transaction_id
LEFT JOIN LRSAdmin.lr_transaction_metadata m ON m.Id = t.transaction_type
LEFT JOIN LRSAdmin.lr_dictionary s ON s.Id = t.transaction_status
OUTER APPLY (SELECT TOP 1 upin, plan_number, block_number, lot_number
             FROM LRSAdmin.lr_spatial_unit
             WHERE refnum = u.unit_uid
             ORDER BY CASE WHEN end_lifespan_version IS NULL THEN 0 ELSE 1 END, id DESC) su
ORDER BY t.create_date DESC, file_number;

DROP TABLE #hit;
DROP TABLE #row;
