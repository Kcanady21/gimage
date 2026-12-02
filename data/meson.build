# The MIME list lives in mime-types.txt so the NixOS module can read the same
# file. Read and strip the comments here rather than keeping a second list.
fs = import('fs')
mime_types = []
foreach line : fs.read('mime-types.txt').strip().split('\n')
  line = line.strip()
  if line != '' and not line.startswith('#')
    mime_types += line
  endif
endforeach

conf = configuration_data()
conf.set('APP_ID', app_id)
conf.set('BIN_NAME', meson.project_name())
conf.set('BINDIR', bindir)
conf.set('MIME_TYPES', ';'.join(mime_types) + ';')

desktop_file = i18n.merge_file(
  input: configure_file(
    input: 'io.github.kcanady21.Gimage.desktop.in.in',
    output: 'io.github.kcanady21.Gimage.desktop.in',
    configuration: conf,
  ),
  output: '@0@.desktop'.format(app_id),
  type: 'desktop',
  po_dir: '../po',
  install: true,
  install_dir: datadir / 'applications',
)

configure_file(
  input: 'io.github.kcanady21.Gimage.service.in',
  output: '@0@.service'.format(app_id),
  configuration: conf,
  install: true,
  install_dir: datadir / 'dbus-1' / 'services',
)

desktop_utils = find_program('desktop-file-validate', required: false)
if desktop_utils.found()
  test('Validate desktop file', desktop_utils, args: [desktop_file])
endif

# The NixOS module reads data/mime-types.txt too; this keeps the generated
# MimeType= line and the module's defaults in step.
python = find_program('python3')
test(
  'MIME list matches desktop file',
  python,
  args: [
    files('../tests/check_mime_types.py'),
    files('mime-types.txt'),
    desktop_file,
  ],
)

appstream_file = i18n.merge_file(
  input: configure_file(
    input: 'io.github.kcanady21.Gimage.metainfo.xml.in.in',
    output: 'io.github.kcanady21.Gimage.metainfo.xml.in',
    configuration: conf,
  ),
  output: '@0@.metainfo.xml'.format(app_id),
  po_dir: '../po',
  install: true,
  install_dir: datadir / 'metainfo',
)

# Validate Appdata
appstreamcli = find_program('appstreamcli', required: false)
if (appstreamcli.found())
  test(
    'Validate metainfo file',
    appstreamcli,
    args: ['validate', '--no-net', appstream_file],
    workdir: meson.current_build_dir(),
  )
endif

subdir('icons')

# GSchema
gschema_conf = configuration_data()
gschema_conf.set('app-id', app_id)
gschema_conf.set('gettext-package', meson.project_name())
configure_file(
  input: 'io.github.kcanady21.Gimage.gschema.xml.in',
  output: '@0@.gschema.xml'.format(app_id),
  configuration: gschema_conf,
  install: true,
  install_dir: datadir / 'glib-2.0' / 'schemas',
)

# Validate GSchema
test(
  'validate-gschema',
  glib_compile_schemas,
  args: ['--strict', '--dry-run', meson.current_source_dir()],
)
