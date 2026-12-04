#!/usr/bin/env python3
"""linux-compat-deb.sh 的端到端测试：用真 .deb 走一遍 Depends 重写与重打包。"""

import os
import shutil
import subprocess
import tempfile
import unittest
from pathlib import Path

SHELL = Path(__file__).with_name('linux-compat-deb.sh')
DEB_ARCH = {'x86_64': 'amd64', 'amd64': 'amd64', 'aarch64': 'arm64', 'arm64': 'arm64'}


def missing_tools():
    return [tool for tool in ('dpkg-deb', 'bash') if shutil.which(tool) is None]


def missing_patchelf():
    return shutil.which('patchelf') is None


def missing_python3():
    return shutil.which('python3') is None


@unittest.skipIf(missing_tools(), f'deb fixture needs {", ".join(missing_tools())}')
class LinuxCompatDebTest(unittest.TestCase):
    def setUp(self):
        self.directory = tempfile.TemporaryDirectory()
        self.addCleanup(self.directory.cleanup)
        self.root = Path(self.directory.name)

    def build_deb(self, depends='zenity, libudev1, libwebkit2gtk-4.1-0, libgtk-3-0',
                  needed=(), name='input.deb', version='1.2.3'):
        tree = self.root / f'tree-{name}'
        (tree / 'DEBIAN').mkdir(parents=True)
        (tree / 'usr/share/doc/dsh-tauri').mkdir(parents=True)
        (tree / 'usr/share/doc/dsh-tauri/README').write_text('fixture\n', encoding='utf-8')
        postinst = tree / 'DEBIAN/postinst'
        postinst.write_text('#!/bin/sh\nexit 0\n', encoding='utf-8')
        postinst.chmod(0o755)
        if needed:
            binary = tree / 'usr/bin/dsh-tauri-fixture'
            binary.parent.mkdir(parents=True)
            shutil.copy2('/bin/true', binary)
            for library in needed:
                subprocess.run(['patchelf', '--add-needed', library, str(binary)],
                               check=True, capture_output=True, text=True)
        fields = [
            'Package: dsh-tauri-fixture',
            f'Version: {version}',
            f'Architecture: {DEB_ARCH[os.uname().machine]}',
            'Maintainer: fixture <fixture@example.invalid>',
        ]
        if depends is not None:
            fields.append(f'Depends: {depends}')
        fields.append('Description: compat fixture')
        (tree / 'DEBIAN/control').write_text('\n'.join(fields) + '\n', encoding='utf-8')
        artifact = self.root / name
        subprocess.run(['dpkg-deb', '--build', str(tree), str(artifact)],
                       check=True, capture_output=True, text=True)
        return artifact

    def rewrite(self, source, drops=('libwebkit2gtk-4.1-0',), adds=('libssl1.1',), if_needed=(), output='output.deb'):
        target = self.root / output
        command = ['bash', str(SHELL), '--input', str(source), '--output', str(target)]
        for package in drops:
            command += ['--drop-depends', package]
        for package in adds:
            command += ['--add-depends', package]
        for mapping in if_needed:
            command += ['--add-depends-if-needed', mapping]
        return target, subprocess.run(command, capture_output=True, text=True)

    def field(self, artifact, name):
        return subprocess.run(['dpkg-deb', '--field', str(artifact), name],
                              check=True, capture_output=True, text=True).stdout.strip()

    def test_drops_fake_webkit_dependency_and_adds_libssl(self):
        artifact = self.build_deb()
        target, result = self.rewrite(artifact)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.field(target, 'Depends'),
                         'zenity, libudev1, libgtk-3-0, libssl1.1')
        self.assertEqual(self.field(target, 'Package'), 'dsh-tauri-fixture')
        self.assertEqual(self.field(target, 'Version'), '1.2.3')
        self.assertEqual(self.field(target, 'Description'), 'compat fixture')
        self.assertEqual(self.field(artifact, 'Depends'),
                         'zenity, libudev1, libwebkit2gtk-4.1-0, libgtk-3-0')

    def test_repack_keeps_payload_and_maintainer_scripts(self):
        artifact = self.build_deb()
        target, result = self.rewrite(artifact)
        self.assertEqual(result.returncode, 0, result.stderr)
        extracted = self.root / 'extracted'
        subprocess.run(['dpkg-deb', '--extract', str(target), str(extracted)],
                       check=True, capture_output=True, text=True)
        self.assertEqual((extracted / 'usr/share/doc/dsh-tauri/README').read_text(encoding='utf-8'),
                         'fixture\n')
        control = self.root / 'control'
        subprocess.run(['dpkg-deb', '--control', str(target), str(control)],
                       check=True, capture_output=True, text=True)
        postinst = control / 'postinst'
        self.assertEqual(postinst.read_text(encoding='utf-8'), '#!/bin/sh\nexit 0\n')
        self.assertTrue(postinst.stat().st_mode & 0o100)

    def test_dependency_already_present_is_not_duplicated(self):
        artifact = self.build_deb(depends='zenity, libssl1.1, libwebkit2gtk-4.1-0')
        target, result = self.rewrite(artifact)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.field(target, 'Depends'), 'zenity, libssl1.1')

    def test_absent_depends_field_gains_the_declared_dependency(self):
        artifact = self.build_deb(depends=None)
        target, result = self.rewrite(artifact)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.field(target, 'Depends'), 'libssl1.1')

    def test_dropping_an_absent_dependency_is_not_an_error(self):
        artifact = self.build_deb(depends='zenity, libudev1')
        target, result = self.rewrite(artifact)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.field(target, 'Depends'), 'zenity, libudev1, libssl1.1')

    def test_surrounding_whitespace_is_normalised(self):
        artifact = self.build_deb(depends=' zenity , libudev1 ')
        target, result = self.rewrite(artifact)
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.field(target, 'Depends'), 'zenity, libudev1, libssl1.1')

    @unittest.skipIf(missing_patchelf() or missing_python3(), 'patchelf and python3 are required for ELF fixtures')
    def test_needed_soname_adds_the_declared_package(self):
        artifact = self.build_deb(needed=('libssl.so.1.1',))
        target, result = self.rewrite(artifact, adds=(), if_needed=('libssl.so.1.1=libssl1.1',))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.field(target, 'Depends'), 'zenity, libudev1, libgtk-3-0, libssl1.1')
        self.assertIn('libssl.so.1.1 is NEEDED', result.stdout)

    @unittest.skipIf(missing_patchelf() or missing_python3(), 'patchelf and python3 are required for ELF fixtures')
    def test_absent_needed_soname_does_not_add_the_package(self):
        artifact = self.build_deb(needed=('libz.so.1',))
        target, result = self.rewrite(artifact, adds=(), if_needed=('libssl.so.1.1=libssl1.1',))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.field(target, 'Depends'), 'zenity, libudev1, libgtk-3-0')
        self.assertIn('libssl.so.1.1 is not NEEDED', result.stdout)

    @unittest.skipIf(missing_patchelf() or missing_python3(), 'patchelf and python3 are required for ELF fixtures')
    def test_crypto_soname_also_counts_as_needing_libssl(self):
        artifact = self.build_deb(needed=('libcrypto.so.1.1',))
        target, result = self.rewrite(
            artifact, adds=(),
            if_needed=('libssl.so.1.1=libssl1.1', 'libcrypto.so.1.1=libssl1.1'))
        self.assertEqual(result.returncode, 0, result.stderr)
        self.assertEqual(self.field(target, 'Depends'), 'zenity, libudev1, libgtk-3-0, libssl1.1')

    @unittest.skipIf(missing_python3(), 'python3 is required to scan ELF NEEDED entries')
    def test_invalid_needed_mapping_is_rejected(self):
        artifact = self.build_deb()
        _, result = self.rewrite(artifact, adds=(), if_needed=('libssl1.1',))
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('expected <soname>=<package>', result.stderr)

    def test_input_and_output_must_differ(self):
        artifact = self.build_deb()
        _, result = self.rewrite(artifact, output='input.deb')
        self.assertNotEqual(result.returncode, 0)
        self.assertEqual(self.field(artifact, 'Depends'),
                         'zenity, libudev1, libwebkit2gtk-4.1-0, libgtk-3-0')

    def test_missing_input_is_rejected(self):
        _, result = self.rewrite(self.root / 'missing.deb')
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('no such input package', result.stderr)

    def test_missing_output_is_rejected(self):
        artifact = self.build_deb()
        result = subprocess.run(['bash', str(SHELL), '--input', str(artifact)],
                                capture_output=True, text=True)
        self.assertNotEqual(result.returncode, 0)
        self.assertIn('usage:', result.stderr)


if __name__ == '__main__':
    unittest.main()
