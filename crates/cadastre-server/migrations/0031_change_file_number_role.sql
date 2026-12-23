-- Change File Number (a file number typed wrong at digitising): administrators may, and so may a
-- supervisor granted this role in Workflow admin.
INSERT INTO cadastre.role (code, description)
VALUES ('cadastre_change_file_number', 'Change a file number typed wrong at digitising (job name, linkage and parcel attributes)')
ON CONFLICT (code) DO NOTHING;
