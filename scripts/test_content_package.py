"""Author-package URL import, integrity, confinement and optional sections."""
import copy
import hashlib
import json
from pathlib import Path
import socket
import tempfile
import unittest
from unittest.mock import Mock, patch

import content_package as package
import download_official_content as content
from test_official_content import Response, archive


def descriptor(sections=('ROUTES', 'TRAINS')):
    return dict(format='openrailsrs-package', format_version=1, id='author-demo',
                name='Paquete de prueba', version='1.0.0', author={'name': 'Autor'},
                license='GPL-3.0-only', contents=list(sections), dependencies=[])


def payload(manifest=None, prefix=''):
    manifest = descriptor() if manifest is None else manifest
    files = [(prefix + package.MANIFEST, json.dumps(manifest)), (prefix + 'LICENSE.txt', 'Author licence')]
    if 'ROUTES' in manifest['contents']:
        files += [(prefix + 'ROUTES/Demo/Demo.trk', 'route'),
                  (prefix + 'ROUTES/Demo/WORLD/tile.w', 'world')]
    if 'TRAINS' in manifest['contents']:
        files += [(prefix + 'TRAINS/TRAINSET/Demo/loco.eng', 'engine'),
                  (prefix + 'TRAINS/CONSISTS/author.con', 'author consist')]
    return archive(files)


class AuthorPackages(unittest.TestCase):
    def test_routes_trains_and_combined_install_from_an_author_zip(self):
        for sections in [('ROUTES',), ('TRAINS',), ('ROUTES', 'TRAINS')]:
            for prefix in ['', 'Author-main/']:
                with self.subTest(sections=sections, prefix=prefix), tempfile.TemporaryDirectory() as tmp:
                    source = content.source_from_url('https://author.example/demo.zip', confirmed=True)
                    body = payload(descriptor(sections), prefix)
                    with patch.object(content, 'emit'):
                        installed = content.install(source, Path(tmp), opener=lambda _: Response(body))
                    meta = json.loads((installed / 'openrailsrs-content.json').read_text())
                    self.assertEqual(meta['package_manifest']['contents'], list(sections))
                    self.assertEqual(bool(meta['routes']), 'ROUTES' in sections)
                    self.assertEqual(bool(meta['stock_files']), 'TRAINS' in sections)
                    self.assertEqual((installed / prefix / 'LICENSE.txt').read_text(), 'Author licence')
                    self.assertEqual(meta['package_root'], prefix.rstrip('/') or '.')
                    self.assertEqual(meta['download_sha256'], hashlib.sha256(body).hexdigest())

    def test_manifest_url_inspection_and_checked_download(self):
        original = descriptor(('TRAINS',))
        body = payload(original)
        remote = original | {'archive': {'url': 'https://files.author.example/v1.zip',
                                         'sha256': hashlib.sha256(body).hexdigest()}}
        source = content.source_from_url('https://author.example/v1/openrailsrs-package.json')
        self.assertTrue(source['requires_confirmation'])
        with patch.object(package, 'public_open', return_value=Response(json.dumps(remote).encode())) as request:
            preview = content.inspect_source(source)
        self.assertEqual(request.call_count, 1, 'Inspection downloads metadata only')
        self.assertEqual(preview['package_manifest'], original)
        self.assertEqual(preview['archive_url'], remote['archive']['url'])
        with tempfile.TemporaryDirectory() as tmp, patch.object(package, 'public_open', return_value=Response(json.dumps(remote).encode())), patch.object(content, 'emit'):
            source = content.source_from_url(source['url'], confirmed=True)
            installed = content.install(source, Path(tmp), opener=lambda _: Response(body))
            self.assertEqual(json.loads((installed/'openrailsrs-content.json').read_text())['package_manifest'], original)

    def test_wrong_checksum_or_changed_descriptor_never_publishes_a_partial_copy(self):
        for mismatch in ('sha256', 'metadata'):
            with self.subTest(mismatch=mismatch), tempfile.TemporaryDirectory() as tmp:
                root = Path(tmp); old = root/'previous';old.mkdir();(old/'original').write_text('unchanged')
                original = descriptor();body = payload(original)
                remote = copy.deepcopy(original)
                if mismatch == 'metadata': remote['dependencies'] = [{'id':'cab','name':'Original cab','files':['TRAINS/TRAINSET/Original/cab.cvf'],'instructions':'Link local original'}]
                remote['archive'] = {'url':'https://author.example/v2.zip', 'sha256':'0'*64 if mismatch == 'sha256' else hashlib.sha256(body).hexdigest()}
                source = content.source_from_url('https://author.example/v2/openrailsrs-package.json', confirmed=True)
                with patch.object(package,'public_open',return_value=Response(json.dumps(remote).encode())), patch.object(content,'emit'), self.assertRaises(ValueError):
                    content.install(source,root,opener=lambda _:Response(body))
                self.assertEqual(sorted(p.name for p in root.iterdir()), ['previous'])
                self.assertEqual((old/'original').read_text(),'unchanged')

    def test_direct_zip_requires_a_valid_matching_root_manifest(self):
        invalid = [archive([('ROUTES/R/R.trk','route'),('ROUTES/R/WORLD/t.w','world')]),
                   payload(descriptor(('TRAINS',))) ]
        # Declared TRAINS but undeclared ROUTES present.
        invalid[1] = archive([(package.MANIFEST,json.dumps(descriptor(('TRAINS',)))),
                              ('TRAINS/TRAINSET/D/loco.eng','engine'),('ROUTES/R/R.trk','route')])
        for body in invalid:
            with tempfile.TemporaryDirectory() as tmp, patch.object(content,'emit'):
                with self.assertRaises(ValueError):
                    content.install(content.source_from_url('https://author.example/pack.zip',True),Path(tmp),opener=lambda _:Response(body))
                self.assertEqual(list(Path(tmp).iterdir()), [])

    def test_documented_examples_build_inspect_and_import_with_matching_hashes(self):
        from build_content_package import build
        examples = Path(__file__).resolve().parents[1] / 'docs/examples/content-packages'
        for name in ('routes-only', 'trains-only', 'routes-and-trains'):
            with self.subTest(example=name), tempfile.TemporaryDirectory() as tmp:
                root=Path(tmp);source=examples/name
                result=build(source,root/'release/package.zip','https://author.example/package.zip')
                remote=Path(result['manifest']).read_bytes();body=Path(result['zip']).read_bytes()
                entry=content.source_from_url('https://author.example/openrailsrs-package.json',True)
                with patch.object(package,'public_open',return_value=Response(remote)),patch.object(content,'emit'):
                    installed=content.install(entry,root/'installed',opener=lambda _:Response(body))
                self.assertTrue((installed/package.MANIFEST).is_file())
                self.assertEqual(json.loads(remote)['archive']['sha256'],hashlib.sha256(body).hexdigest())
                self.assertEqual((installed/'LICENSE.txt').read_bytes(),(source/'LICENSE.txt').read_bytes())
                self.assertFalse((source/'package.zip').exists())

    def test_resource_only_and_formation_only_train_packages_are_valid(self):
        for file in ['TRAINS/TRAINSET/Original/CABVIEW/cab.cvf','TRAINS/CONSISTS/author.con']:
            with self.subTest(file=file), tempfile.TemporaryDirectory() as tmp, patch.object(content,'emit'):
                body=archive([(package.MANIFEST,json.dumps(descriptor(('TRAINS',)))),(file,'original resource')])
                dest=content.install(content.source_from_url('https://author.example/assets.zip',True),Path(tmp),opener=lambda _:Response(body))
                meta=json.loads((dest/'openrailsrs-content.json').read_text());self.assertEqual(meta['stock_files'],[])

    def test_dependency_paths_schema_versions_and_ambiguous_roots_are_rejected(self):
        for change in [dict(format_version=2),dict(format_version=True),dict(contents=[]),dict(contents=['TRAINS','TRAINS']),
                       dict(contents=['GLOBAL']),dict(dependencies=[{'id':'bad','name':'Original','instructions':'Link original','files':['../secret.cvf']}])]:
            with self.subTest(change=change), self.assertRaises(ValueError): package.validate_manifest(descriptor() | change)
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp);(root/package.MANIFEST).write_text(json.dumps(descriptor()));(root/'nested').mkdir();(root/'nested'/package.MANIFEST).write_text(json.dumps(descriptor()))
            with self.assertRaisesRegex(ValueError,'varios'):package.find_manifest(root,True)

    def test_new_urls_cannot_install_without_author_confirmation_or_alias_path_case(self):
        first=content.source_from_url('https://author.example/Pack.zip')
        second=content.source_from_url('https://author.example/pack.zip')
        self.assertNotEqual(first['id'],second['id'])
        with tempfile.TemporaryDirectory() as tmp, self.assertRaisesRegex(ValueError,'Confirmá'):
            content.install(first,Path(tmp),opener=lambda _:self.fail('Unconfirmed URL must not download'))

    def test_public_transport_blocks_private_dns_and_pins_the_validated_socket(self):
        for address in ['127.0.0.1','10.0.0.1','169.254.169.254','::1','fc00::1','::ffff:127.0.0.1',
                        '224.0.0.1','ff02::1','64:ff9b::a00:1','2002:0a00:0001::1']:
            with self.subTest(ip=address), patch.object(socket,'getaddrinfo',return_value=[(socket.AF_INET,socket.SOCK_STREAM,6,'',(address,443))]), patch.object(socket,'create_connection') as connect, self.assertRaises(ValueError):
                package.PublicConnection('author.example').connect()
            connect.assert_not_called()
        context=Mock();sock=Mock()
        with patch.object(package,'public_addresses',return_value=['93.184.216.34']), patch.object(socket,'create_connection',return_value=sock) as connect:
            package.PublicConnection('author.example',context=context).connect()
        self.assertEqual(connect.call_args.args[0],('93.184.216.34',443))
        context.wrap_socket.assert_called_once_with(sock,server_hostname='author.example')

    def test_manifest_limits_and_duplicate_json_fields_are_rejected(self):
        for data in [b'x'*(package.MAX_MANIFEST+1), b'{"format":1,"format":2}', b'['*1200+b']'*1200, b'\xff']:
            with self.subTest(size=len(data)), self.assertRaises(ValueError):package.validate_manifest(package.load_manifest(data))

    def test_local_builder_rejects_external_symlinks_and_preserves_empty_native_folders(self):
        from build_content_package import build
        with tempfile.TemporaryDirectory() as tmp:
            root=Path(tmp);source=root/'source';source.mkdir();(source/package.MANIFEST).write_text(json.dumps(descriptor(('ROUTES',))))
            route=source/'ROUTES/Demo';(route/'WORLD').mkdir(parents=True);(route/'Demo.trk').write_text('route')
            result=build(source,root/'release.zip')
            with content.zipfile.ZipFile(result['zip']) as z:self.assertIn('ROUTES/Demo/WORLD/',z.namelist())
            outside=root/'private';outside.write_text('private')
            (source/'private-link').symlink_to(outside)
            with self.assertRaises(ValueError):build(source,root/'must-not-exist.zip')
            self.assertFalse((root/'must-not-exist.zip').exists())
            self.assertEqual(outside.read_text(),'private')

    def test_redirects_cannot_change_host_or_reach_private_services(self):
        for url in ['http://author.example/a.zip','https://127.0.0.1/a.zip','https://another.example/a.zip','https://author.example/a.zip?token=secret']:
            with self.subTest(url=url), self.assertRaises(ValueError):package.same_origin('https://author.example/a.zip',url)
        package.same_origin('https://author.example/a.zip','https://author.example/v2/a.zip')


if __name__ == '__main__': unittest.main()
