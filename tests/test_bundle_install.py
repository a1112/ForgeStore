"""Offline bundle installer must leave a verifiable image receipt."""
import hashlib
import io
import json
from pathlib import Path
import tarfile
import tempfile
from types import SimpleNamespace
import unittest

from scripts.build_bundle import build
from scripts.install_bundle import install


def digest(data: bytes) -> str:
    return hashlib.sha256(data).hexdigest()


def bundle(path: Path, *, bad_hash=False, linked=False, crlf_script=False):
    payloads = {
        "/usr/bin/forge-store-service": (b"service", "0755"),
        "/usr/lib/systemd/user/forge-store.service": (b"[Install]\nWantedBy=default.target\n", "0644"),
        "/usr/share/forge-store/flatpak/repo-v1/config": (b"[core]\nrepo_version=1\n", "0644"),
        "/usr/share/forge-store/flatpak/repo-v2/config": (b"[core]\nrepo_version=1\n", "0644"),
    }
    if crlf_script:
        payloads["/usr/lib/forge-store/provision-flatpak-fixture"] = (b"#!/bin/sh\r\nexit 0\r\n", "0755")
    records = [{"path": target, "sha256": "0" * 64 if bad_hash else digest(data),
                "mode": mode, "size": len(data)}
               for target, (data, mode) in sorted(payloads.items())]
    manifest = {"schemaVersion": 1, "sourceCommit": "a" * 40, "files": records}
    with tarfile.open(path, "w:gz") as archive:
        for target, (data, mode) in sorted(payloads.items()):
            info = tarfile.TarInfo(target.lstrip("/"))
            info.mode = int(mode, 8)
            if linked and target.endswith("forge-store-service"):
                info.type = tarfile.SYMTYPE
                info.linkname = "/etc/passwd"
                archive.addfile(info)
            else:
                info.size = len(data)
                archive.addfile(info, io.BytesIO(data))
        data = json.dumps(manifest).encode()
        info = tarfile.TarInfo("bundle-manifest.json")
        info.size = len(data)
        archive.addfile(info, io.BytesIO(data))
    return manifest


class BundleInstallTest(unittest.TestCase):
    def test_installs_exact_files_and_enabled_user_service(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            archive = root / "bundle.tar.gz"
            manifest = bundle(archive)
            image = root / "image"
            image.mkdir()
            receipt = install(archive, image)
            self.assertEqual(receipt["files"], manifest["files"])
            self.assertEqual(receipt["bundleSha256"], digest(archive.read_bytes()))
            self.assertTrue(receipt["serviceEnabled"])
            self.assertEqual((image / "usr/bin/forge-store-service").read_bytes(), b"service")
            link = image / "etc/systemd/user/default.target.wants/forge-store.service"
            self.assertEqual(link.readlink().as_posix(), "/usr/lib/systemd/user/forge-store.service")
            for version in ("repo-v1", "repo-v2"):
                self.assertTrue((image / f"usr/share/forge-store/flatpak/{version}/tmp/cache").is_dir())
                self.assertTrue((image / f"usr/share/forge-store/flatpak/{version}/state").is_dir())

    def test_rejects_wrong_digest_and_linked_member(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            archive = root / "bundle.tar.gz"
            bundle(archive, bad_hash=True)
            (root / "image").mkdir()
            with self.assertRaises(ValueError):
                install(archive, root / "image")
            bundle(archive, linked=True)
            with self.assertRaises(ValueError):
                install(archive, root / "image")
            bundle(archive, crlf_script=True)
            with self.assertRaises(ValueError):
                install(archive, root / "image")

    def test_destination_conflicts_leave_the_existing_image_intact(self):
        for conflicting_path, is_directory in (
            ("usr/lib/systemd/user/forge-store.service", True),
            ("usr/share/forge-store/flatpak/repo-v1/state", False),
            ("etc/systemd/user/default.target.wants/forge-store.service", False),
        ):
            with self.subTest(path=conflicting_path), tempfile.TemporaryDirectory() as name:
                root = Path(name)
                archive = root / "bundle.tar.gz"
                bundle(archive)
                image = root / "image"
                binary = image / "usr/bin/forge-store-service"
                binary.parent.mkdir(parents=True)
                binary.write_bytes(b"old service")
                conflict = image / conflicting_path
                conflict.parent.mkdir(parents=True)
                if is_directory:
                    conflict.mkdir()
                else:
                    conflict.write_bytes(b"existing image file")
                before = set(image.rglob("*"))

                with self.assertRaises(ValueError):
                    install(archive, image)

                self.assertEqual(binary.read_bytes(), b"old service")
                self.assertEqual(set(image.rglob("*")), before)


class BundleBuildTest(unittest.TestCase):
    def test_missing_tuf_or_flatpak_inputs_prevent_bundle_creation(self):
        with tempfile.TemporaryDirectory() as name:
            root = Path(name)
            source = Path(__file__).resolve().parents[1]
            args = SimpleNamespace(service_binary=root / "bin/forge-store-service",
                                   ui_stage=root / "ui", candidate_v1=source / "catalogue/candidate-v1/tuf",
                                   candidate_v2=source / "catalogue/candidate-v2/tuf", fixture_dir=root / "fixtures",
                                   flatpak_dir=root / "flatpak", source_root=source, output=root / "bundle.tar.gz",
                                   source_commit="a" * 40)
            for path in (
                args.service_binary, args.ui_stage / "bin/forge-store-ui",
                args.ui_stage / "share/applications/forge-store.desktop",
                args.ui_stage / "share/icons/hicolor/scalable/apps/forge-store.svg",
                args.ui_stage / "share/forge-store/ui-manifest-v1.json",
                args.flatpak_dir / "forge-store-fixture-public.gpg",
                args.flatpak_dir / "repo-v1/config", args.flatpak_dir / "repo-v2/config",
            ):
                path.parent.mkdir(parents=True, exist_ok=True)
                path.write_bytes(b"fixture")
            args.fixture_dir.mkdir()
            fixtures = {}
            for version in ("1.0.0", "2.0.0"):
                fixture = args.fixture_dir / f"fixture-{version}.forgepkg"
                data = version.encode()
                fixture.write_bytes(data)
                fixtures[version] = {"file": fixture.name, "sha256": digest(data), "size": len(data)}
            (args.fixture_dir / "receipt.json").write_text(json.dumps({"packages": fixtures}), encoding="utf-8")

            original = args.candidate_v1
            args.candidate_v1 = root / "missing-tuf"
            with self.assertRaisesRegex(ValueError, "missing TUF input"):
                build(args)
            self.assertFalse(args.output.exists())

            args.candidate_v1 = original
            flatpak_config = args.flatpak_dir / "repo-v2/config"
            flatpak_config.unlink()
            with self.assertRaisesRegex(ValueError, "missing Flatpak repository config"):
                build(args)
            self.assertFalse(args.output.exists())

            flatpak_config.write_bytes(b"fixture")
            self.assertEqual(build(args)["sha256"], digest(args.output.read_bytes()))


if __name__ == "__main__":
    unittest.main()
