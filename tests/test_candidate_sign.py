"""Public candidates include the exact reviewed receipts and exclude installers."""

import hashlib
import json
from pathlib import Path
import tempfile
import unittest
from unittest.mock import patch

from scripts.sign_candidate_catalog import sign


class CandidateSigningTest(unittest.TestCase):
    def run_signing(self, directory, *, mismatched_receipt=False):
        targets = directory / "input"
        targets.mkdir()
        catalogue = targets / "catalogue.json"
        receipt = targets / "windows-fixture.acceptance.json"
        installer = targets / "fixture.exe"
        catalogue.write_text(json.dumps({"entries": [{"compatibility": {
            "status": "tested", "evidence": f"{receipt.name}#fixture"
        }}]}), encoding="utf-8")
        receipt.write_bytes(b'{"application":"fixture"}\r\n')
        installer.write_bytes(b"synthetic installer")
        trusted_root = directory / "trusted-root.json"
        trusted_root.write_text("{}", encoding="utf-8")
        private = directory / "private"
        public = directory / "public"

        def mock_tuftool(*args, **kwargs):
            records = {}
            for source in (catalogue, receipt, installer):
                data = source.read_bytes()
                digest = hashlib.sha256(data).hexdigest()
                if mismatched_receipt and source == receipt:
                    digest = "0" * 64
                records[source.name] = {"length": len(data), "hashes": {"sha256": digest}}
            metadata = private / "metadata"
            metadata.mkdir(parents=True)
            for name in ("1.root.json", "4.snapshot.json", "timestamp.json"):
                (metadata / name).write_text("{}", encoding="utf-8")
            (metadata / "4.targets.json").write_text(json.dumps({"signed": {"targets": records}}), encoding="utf-8")

        with patch("scripts.sign_candidate_catalog.subprocess.run", side_effect=mock_tuftool):
            sign(Path("tuftool"), trusted_root, directory / "unused-key", targets,
                 private, public, 4, "2027-01-01T00:00:00Z")
        return catalogue, receipt, public

    def test_copies_referenced_receipt_but_keeps_installer_private(self):
        with tempfile.TemporaryDirectory() as name:
            catalogue, receipt, public = self.run_signing(Path(name))
            expected = {}
            for source in (catalogue, receipt):
                data = source.read_bytes()
                expected[f"{hashlib.sha256(data).hexdigest()}.{source.name}"] = data
            actual = {path.name: path.read_bytes() for path in (public / "targets").iterdir()}
            self.assertEqual(actual, expected)

    def test_refuses_a_receipt_that_differs_from_the_signed_target(self):
        with tempfile.TemporaryDirectory() as name:
            directory = Path(name)
            with self.assertRaisesRegex(ValueError, "public target differs from signed metadata"):
                self.run_signing(directory, mismatched_receipt=True)
            self.assertFalse((directory / "public").exists())


if __name__ == "__main__":
    unittest.main()
