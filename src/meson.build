cargo = find_program('cargo', required: true)

manifest_path = meson.project_source_root() / 'src' / 'Cargo.toml'
target_dir = meson.project_build_root() / 'src' / 'target'

if get_option('buildtype') == 'release'
  rust_profile = 'release'
  profile_args = ['--release']
else
  rust_profile = 'debug'
  profile_args = []
endif

cargo_env = environment()
cargo_env.set('CARGO_HOME', meson.project_build_root() / 'cargo-home')

custom_target(
  'cargo-build',
  build_by_default: true,
  build_always_stale: true,
  output: 'rookieide',
  console: true,
  install: true,
  install_dir: get_option('bindir'),
  env: cargo_env,
  command: [
    cargo, 'build',
    '--no-default-features',
    '--manifest-path', manifest_path,
    '--target-dir', target_dir,
  ] + profile_args + [
    '&&',
    'cp',
    target_dir / rust_profile / 'rookieide',
    '@OUTPUT@',
  ],
)