#!/usr/bin/env python3
"""Regenerate the user gallery in the manifest SDK with fictional, isolated data."""
import argparse
import importlib.util
import json
import os
from pathlib import Path
import subprocess
import sys
import tempfile

ROOT = Path(__file__).resolve().parents[1]
sys.dont_write_bytecode = True


def inside_sdk(output, language, cache):
    if not Path('/usr/lib/sdk/rust-stable/bin/cargo').is_file():
        raise RuntimeError('A extensão Rust do manifesto não está disponível no SDK GNOME 50.')
    env = os.environ.copy()
    env.update(PATH='/usr/lib/sdk/rust-stable/bin:' + env['PATH'], CARGO_HOME=str(cache))
    build = subprocess.run(
        ['cargo', 'test', '--locked', '--offline', '--bin', 'drivesync', '--no-run', '--message-format=json'],
        cwd=ROOT, env=env, check=False, text=True, stdout=subprocess.PIPE,
    )
    executable = None
    for line in build.stdout.splitlines():
        event = json.loads(line)
        if event.get("reason") == "compiler-message":
            print(event["message"].get("rendered", ""), file=sys.stderr, end="")
        if event.get('reason') == 'compiler-artifact' and event.get('profile', {}).get('test') and event.get('target', {}).get('name') == 'drivesync':
            executable = event.get('executable')
    if build.returncode:
        raise RuntimeError("Screenshot fixture compilation failed.")
    if executable is None:
        raise RuntimeError('Cargo não informou o executável da galeria.')
    with tempfile.TemporaryDirectory(prefix='drivesync-screenshots-') as directory, tempfile.TemporaryDirectory(prefix='.capture-', dir=output) as gallery:
        profile = Path(directory)
        for variable, child in [('XDG_DATA_HOME', 'data'), ('XDG_CONFIG_HOME', 'config'), ('XDG_CACHE_HOME', 'cache')]:
            path = profile / child
            path.mkdir(mode=0o700)
            env[variable] = str(path)
        staging = Path(gallery)
        catalog = profile / 'locale/pt_BR/LC_MESSAGES/drivesync.mo'
        catalog.parent.mkdir(parents=True)
        subprocess.run(['msgfmt', '--check', '-o', str(catalog), str(ROOT / 'po/pt_BR.po')], check=True)
        env.update(
            LANGUAGE=language, LANG=language + '.UTF-8', LC_ALL=language + '.UTF-8',
            GTK_A11Y='none', GDK_BACKEND='wayland', GSK_RENDERER='cairo',
            GSETTINGS_BACKEND='memory',
            DRIVESYNC_SCREENSHOT_OUTPUT=str(staging), DRIVESYNC_SCREENSHOT_LOCALE_DIR=str(profile / 'locale'),
        )
        env.pop('GTK_THEME', None)
        log_path = ROOT / '_build/screenshots' / language / 'capture.log'
        log_path.parent.mkdir(parents=True, exist_ok=True)
        with log_path.open('w') as log:
            result = subprocess.run(
                [executable, 'screenshots::capture_user_gallery', '--exact', '--ignored', '--nocapture', '--test-threads=1'],
                env=env, cwd=ROOT, stdout=log, stderr=subprocess.STDOUT, timeout=180,
            )
        if result.returncode:
            raise RuntimeError(f'A captura falhou. Consulte {log_path}')
        manifest = json.loads((staging / 'manifest.json').read_text())
        for shot in manifest['screenshots']:
            if not (staging / shot['file']).is_file():
                raise RuntimeError(f'Captura ausente: {shot["file"]}')
        for shot in manifest['screenshots']:
            (staging / shot['file']).replace(output / shot['file'])
        (staging / 'manifest.json').replace(output / 'manifest.json')
        print(f'{len(manifest["screenshots"])} screenshots atualizados em {output}', flush=True)


def main():
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument('--language', choices=('pt_BR', 'en_US'), default='pt_BR', help='Idioma da interface (padrão: pt_BR).')
    parser.add_argument('--output', type=Path, help='Diretório de saída (padrão: data/screenshots/IDIOMA).')
    parser.add_argument('--inside-sdk', action='store_true', help=argparse.SUPPRESS)
    parser.add_argument('--cargo-cache', type=Path, help=argparse.SUPPRESS)
    args = parser.parse_args()
    output = (args.output or ROOT / 'data/screenshots' / args.language).resolve()
    output.mkdir(parents=True, exist_ok=True)
    if args.inside_sdk:
        inside_sdk(output, args.language, args.cargo_cache)
        return
    # Use the installed app identity for GTK's SVG loader sandbox; execute the
    # checkout's test binary, never the installed application's entry point.
    app = None
    for candidate in ('com.rtosta.DriveSync.Devel', 'com.rtosta.DriveSync'):
        result = subprocess.run(['flatpak', 'info', '--show-metadata', candidate], capture_output=True, text=True)
        if result.returncode == 0 and any(line.startswith('sdk=org.gnome.Sdk/') and line.endswith('/50') for line in result.stdout.splitlines()):
            app = candidate
            break
    if app is None:
        raise RuntimeError('Instale o Flatpak do DriveSync com o SDK GNOME 50 e a extensão Rust do manifesto antes de gerar a galeria.')
    caches = [Path(os.environ['CARGO_HOME'])] if 'CARGO_HOME' in os.environ else [ROOT / '_build/cargo-home', Path.home() / '.cargo']
    cache = next((path.resolve() for path in caches if (path / 'registry').is_dir()), None)
    if cache is None:
        raise RuntimeError('Cache Cargo indisponível. Compile o projeto no SDK antes de gerar a galeria offline.')
    with tempfile.TemporaryDirectory(prefix='drivesync-screenshot-run-') as folder:
        # Reuse the existing isolated compositor lifecycle from the GTK checks.
        spec = importlib.util.spec_from_file_location('gtk_checks', ROOT / 'scripts/tests/check-gtk.py')
        checks = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(checks)
        command = [
            'flatpak', 'run', '--devel', '--unshare=network', '--no-talk-name=org.freedesktop.secrets',
            '--command=python3', f'--filesystem={ROOT}', f'--filesystem={cache}', f'--filesystem={output}',
            app, str(Path(__file__).resolve()), '--inside-sdk', '--language', args.language,
            '--output', str(output), '--cargo-cache', str(cache),
        ]
        result = checks.run_headless(command, Path(folder), monitor="1600x1200")
        if result:
            raise RuntimeError('A geração de screenshots falhou.')


if __name__ == '__main__':
    try:
        main()
    except (RuntimeError, subprocess.CalledProcessError, subprocess.TimeoutExpired, OSError) as error:
        sys.exit(str(error))
