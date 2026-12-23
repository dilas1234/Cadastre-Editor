# 15 — Resilience and recovery (lessons from the power cut of 20 Nov 2026)

On 20 Nov 2026 a power surge hit PLAGIS at about 10:15. Several files that the lodgement / demand notice desk was
working on "disappeared", the Aumentum Cadastre server on .6 crashed, and by the afternoon nobody new could sign in
to the Registry. Nothing was deleted, but it took most of a day of SQL queries to find out what had happened.

This document records what failed and why, and turns each failure into a **requirement for the replica**. It also
keeps the recovery steps for the old system, which stays in use until cut-over. The incident detail is in
§1, the requirements in §3, and the runbook in §4.

No personal data is recorded here: files are named by file number and transaction number only.

## 1. What happened on 20 Nov 2026

| Time (Registry clock, ~19 min fast) | Event | Evidence |
|---|---|---|
| 18 Nov 16:14 | PL69167 lodged as `PLS000143674` (APRO). Fees and demand notice `INV000051488` saved | `lr_transaction`, `lr_payment_transaction` |
| 18 Nov 16:14 – 19 Nov 10:44 | PL69168 reserved and never saved (`lr_launit` id …53546 missing). `PLS000143676` (19 Nov 10:16, APRO) saved with documents, no applicant, no property, fee list without amounts | `lr_launit` id gap; query of 19 Nov transactions |
| 20 Nov 09:44 | PL69170 saved normally (`PLS000143688`) | `lr_launit` |
| 20 Nov 09:58 / 10:14 | `PLS000143691`, `PLS000143694` (APRO) saved with documents only: no applicant, no property, fee lines with no amounts, no demand notice number | `lr_transaction_document`, `lr_payment_transaction` |
| 20 Nov ~10:15 | Power surge. PL69171 had been reserved on screen and was never saved (`lr_launit` id …53549 missing). Nothing was returned to `lr_simplecounter_pool` | `lr_launit` id gap; empty pool |
| 20 Nov ~10:20 | Aumentum Cadastre server on .6 stopped (service `ILS MultiCadastre Server`, exit 1067); later hung in STOP_PENDING and was killed and restarted | `sc query`, System log |
| 20 Nov 12:06 | Lodgement resumed: PL69172–PL69176 saved with no gaps | `lr_launit` |
| 20 Nov afternoon | `AuthenticationService.startSession` refused every new sign-in: *"The number of authenticated users has exceeded the number of supported by license."* Sessions of the clients killed by the surge still held their licence places | SOAP fault `<detail><message>` |
| 20 Nov 12:47 | `lr_simplecounter` `property_number` = 69178 while the highest saved file was PL69176: PL69177–PL69178 reserved by open (or lost) wizards | `lr_simplecounter` |

PL67459 (an earlier, unrelated file of one of the applicants) was found by name; the 20 Nov lodgement itself had no
applicant saved, so it could only be matched to its paper file by **document dates** and by the **Application Form
scan** attached to the transaction.

## 2. Failure modes found

| # | Failure | Root cause in the old system | Source |
|---|---|---|---|
| F1 | **File numbers lost** (PL69168, PL69171) | The Desktop reserves a `property_number` (`GenerateNumber`) when a property is added in the wizard. It is written on Save; Cancel/Discard returns it to `lr_simplecounter_pool` (`HandleCounterPoolForCancel`). A power cut or crash does neither, so the number is gone; the counter has already moved on | 05 §1.5 step 5; 11 §1 ("Cancel … returns reserved numbers to the pool"); 02 §5.4 |
| F2 | **Half-saved lodgements** (transaction + documents, no applicant / property / fee amounts) | One lodgement is written in several steps (batch, transaction, documents, then parties, properties and fees later in the wizard), not in one database transaction | `PLS000143676`, `…691`, `…694` (§1) |
| F3 | **Invisible work** (PL69167 complete but "missing") | The open task is unassigned (`JBPM_TASKINSTANCE.ACTORID_` null, pooled to the Intake swimlane). It is in no one's personal list, and nothing tells a supervisor | `lr_process_history`, `JBPM_TASKINSTANCE` |
| F4 | **Licence places held by dead sessions** | `authentication.ticket.ticketsExpire=false`: a ticket lives until `endSession`. A killed client never calls it, so its licence place stays taken until JBoss restarts | 06 §2.3 |
| F5 | **Hidden error text** | The Registry puts the real reason in the SOAP fault's `<detail><message>` and leaves `<faultstring>` empty. Clients that read only `<faultstring>` (including the Cadastre's `lrs.rs`) show "HTTP 500:" and nothing else. A fake user gets "Logon failure: unknown user name or bad password", which sent the diagnosis the wrong way | SOAP faults captured 20 Nov |
| F6 | **No audit of number issue / save failure** | Nothing records "number X reserved for transaction Y by user Z at time T" or "save never completed". The investigation had to infer it from id gaps in `lr_launit` | §1 |
| F7 | **Services not resilient to a reboot** | The Aumentum Cadastre service crashed at start-up (exit 1067), did not restart itself, and hung on stop | `sc query`, System log on .6 |
| F8 | **Backups** | Last full backup of LRS43 2026-10-06; SQL Server Agent is stopped, so no scheduled backups run (01 §6) | 06 §1 |

## 3. Requirements for the replica

Each requirement names the phase in [09](09-build-phases.md) where it belongs and how it is tested. They are
**parity-phase requirements**, not upgrades: the replica must not repeat F1–F6.

| # | Requirement | How | Phase | Test |
|---|---|---|---|---|
| RS1 | **A number is issued in the same database transaction as the record that uses it** | Take `property_number` (and every other counter) with the `UPDATE … OUTPUT` of D1 *inside* the save transaction. Until the save, the screen shows "number assigned on save". A crash then rolls back both the record and the number: nothing is lost | R1, R4 | Kill the server process between "add property" and "save", and kill it during the save: the counter and `lr_launit` agree afterwards, and no number is missing |
| RS2 | **If a number must be shown before saving, the reservation expires** | A reservation table in `plagis_ext` (number, counter, transaction, user, workstation, reserved at, expires at). A background job returns expired reservations to `lr_simplecounter_pool` in the **same row format the old Desktop writes** (capture one real row first, §5), so the old server re-issues them too | R1 | A reservation left open past its expiry reappears in the pool and is the next number issued |
| RS3 | **One save = one database transaction** | A lodgement (batch, transaction, parties, properties, fees, documents' rows) is written all-or-nothing. Scans are uploaded first to a staging area and only linked in the save transaction | R1, R4, R5 | Fault injection at every step of the save leaves either the full lodgement or nothing |
| RS4 | **Work in progress is a server-side draft, saved continuously** | The wizard state is kept as a draft in `plagis_ext`, autosaved every few seconds, separate from `LRSAdmin` rows. After a power cut the officer reopens the draft where they stopped (the Cadastre editor already works this way). The draft becomes real rows only on Save (RS3) | R4 | Close the browser mid-lodgement and reopen: nothing typed is lost |
| RS5 | **Stuck-work dashboard** | A supervisor view listing: open tasks unassigned longer than a set time; transactions without applicant or property; fee lists without amounts or demand notice; numbers reserved but unused; drafts older than a day. Each row links to the file | R3, R9 | Seeded test cases appear on the dashboard |
| RS6 | **Sessions expire unless kept alive** | Tickets have a short idle expiry; the client sends a heartbeat. An expired session frees its licence place within minutes. The admin page lists sessions (user, workstation, start, last seen) and can end one. The replica contract's `AuthenticationService` keeps working for the Cadastre, MCServer and GISViewer: they sign in per operation and end their session (verify each client copes with an expired ticket by signing in again) | R1, R9, R10 | Kill a client: its place is free after the expiry; the Cadastre keeps working |
| RS7 | **Append-only event log** | Every number reserved, issued, returned or expired; every save started, committed or failed; every task claim, completion and reassignment; with user, workstation and time. Kept in `plagis_ext`, never updated or deleted | R1, R3 | The §1 timeline can be rebuilt with one query |
| RS8 | **Errors carry the real reason** | Every fault shown to a user or written to a log includes the underlying message (for SOAP: `<detail><message>` as well as `<faultstring>`). The replica's own SOAP faults put the reason in `<faultstring>` too | R1, R10 | A licence-limit or bad-password fault shows its text end to end |
| RS9 | **Recovery actions are business actions, not SQL** | The admin tools can: reassign or release an orphaned task; reopen a half-saved lodgement; re-issue a lost number through the pool. So a power cut never needs hand-written SQL on the live database (01 §5 rule 1) | R9 | Each action is done from the admin page on a seeded broken file |
| RS10 | **Start-up is ordered and self-healing** | Services start after SQL Server and the document store are ready, restart themselves after a crash, and report health with a reason | R1, R10 | Reboot the test server: everything comes back with no manual step |

## 4. Recovery on the old system (until cut-over)

Use these in order. All queries are read-only unless marked.

1. **Can people sign in?** If the Cadastre banner says "Registry refused: AuthenticationService HTTP 500:" with nothing
   after it, sign in once with the configured account and read `<detail><message>`. "Exceeded the number of supported
   by license" means dead sessions hold the licence places: Registry admin web UI → Administration → User Sessions →
   delete the stale ones, or restart the Windows service `LRSAS` on .5 (signs everyone out).
2. **Find the file** by file number: `lr_launit.unit_uid` → `lr_transaction_launit` → `lr_transaction`, then its open
   step in `lr_process_history` joined to `JBPM_TASKINSTANCE` (`ISOPEN_`, `ACTORID_`). All tables are in schema
   `LRSAdmin`. Fee lines carry no `property_number`: join them on `transaction_id`.
3. **Complete but unclaimed** (open step, `ACTORID_` null): an officer of the swimlane group claims it from the group
   queue in the Desktop. Nothing to fix in the database.
4. **Lost number** (`lr_launit` id gap, number not in `lr_simplecounter_pool`): list transactions created since the
   incident with no `lr_transaction_launit` row. Match each to its paper file by the names on
   `lr_transaction_party` / `lr_batch_party`, or, if none were saved, by document submission dates and the attached
   Application Form scan. The officer then completes it in the Desktop; a new number is issued.
5. **The lost number must be used anyway** (management decision):
   - *Preferred*: let the Registry re-issue it. Have the Desktop write one real pool row (start a new lodgement, add a
     property, Cancel), copy that row with the lost value, then immediately attach the property on the right
     application, with other lodgement paused. Remove the row at once if it was not used.
   - *Fallback*: complete the file normally, back up LRS43, then rename the new number with
     `scripts/registry/rename-file-number-PL69171.sql` (dry run by default; checks before it changes anything). This
     breaks 01 §5 rule 1 and needs PLAGIS approval; restart `LRSAS` afterwards.
6. **Leftover half-saved lodgements** that match no paper file: Withdraw them at Lodge Application, so the queue stays
   clean.

## 5. Infrastructure (for PLAGIS ICT)

- **UPS** on the servers (.2, .5, .6, .11) and on the lodgement / demand notice PCs, long enough for a clean save and
  shutdown. This alone would have prevented 20 Nov.
- **Backups**: nightly full backup of LRS43 plus transaction-log backups during the day (the database is already in
  FULL recovery). Start SQL Server Agent or schedule them another way. Test a restore.
- **Services**: delayed automatic start and restart-on-failure for `LRSAS`, SQL Server and the Aumentum Cadastre
  service (set on .6 on 20 Nov: `sc config "ILS MultiCadastre Server" start= delayed-auto` and
  `sc failure … actions= restart/60000/restart/60000/restart/60000`).
- **Time**: every server and PC syncs from the domain controller (PLAGISPROJECT, 10.10.10.2). The Registry clock runs
  ~19 minutes fast, and a certificate service on .6 logged a time difference on 20 Nov.

## 6. Open items

- Capture one real `lr_simplecounter_pool` row written by the Desktop (`Hjtype`, `counter` as name or id,
  `ref_number`) before RS2 or the §4 step 5 pool route is built or used. Columns known: `Id` (identity), `Hjtype`,
  `counter`, `value`, `ref_number`, `modify_date`.
- Confirm at which wizard step the Desktop writes the batch / transaction rows (F2), from the decompiled
  `AssessWorker` save path, so the RS3 tests cover the same steps.
- Confirm how the Cadastre, MCServer and GISViewer react to an expired ticket (RS6).
