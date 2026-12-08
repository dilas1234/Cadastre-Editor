/* ============================================================================
   Scanning unit: "cannot upload more than 35 pages" - is 35 a hard ceiling?

   READ ONLY. Run in SSMS on 10.10.10.5, database LRS43.
   lr_source_document.page_count is set by the Registry Desktop when a scanned
   document is saved, so it shows how many pages documents really have.

   Read the results like this:
     - Query 1: if nothing is ever above 35 (or the count stops dead at 35),
       the limit is a fixed one. If documents with 36+ pages exist, the limit
       depends on something else (page size, PC, network, date).
     - Query 2: the largest documents and when they were saved. If 36+ page
       documents exist but stop after a certain date, something changed then.
     - Query 3: per month, the largest document saved. Same question over time.
   ============================================================================ */
USE LRS43;
SET NOCOUNT ON;

-- 1. How many documents have each page count, from 30 pages up.
SELECT page_count, COUNT(*) AS documents
FROM LRSAdmin.lr_source_document
WHERE page_count >= 30
GROUP BY page_count
ORDER BY page_count;

-- 2. The 25 largest documents and when they were last saved.
SELECT TOP 25 id, document_number, page_count, create_date, modified_at, modified_by
FROM LRSAdmin.lr_source_document
WHERE page_count IS NOT NULL
ORDER BY page_count DESC, modified_at DESC;

-- 3. Largest document saved each month (last 24 months).
SELECT CONVERT(char(7), modified_at, 120) AS month,
       MAX(page_count)                     AS largest,
       SUM(CASE WHEN page_count > 35 THEN 1 ELSE 0 END) AS over_35,
       COUNT(*)                            AS documents_saved
FROM LRSAdmin.lr_source_document
WHERE modified_at >= DATEADD(month, -24, GETDATE()) AND page_count IS NOT NULL
GROUP BY CONVERT(char(7), modified_at, 120)
ORDER BY month;
