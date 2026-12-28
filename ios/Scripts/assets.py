"""Compile the project's existing Kubai symbols into iOS vector image sets."""
import json
from pathlib import Path
import re
import shutil

IOS = Path(__file__).resolve().parents[1]
ROOT = IOS.parent
ASSETS = ROOT / 'design/assets'
CATALOG = IOS / 'Generated/Assets.xcassets'
INFO = {'version': 1, 'author': 'xcode'}


def update(file, contents):
    file.parent.mkdir(parents=True, exist_ok=True)
    if not file.exists() or file.read_bytes() != contents:
        file.write_bytes(contents)


def metadata(folder, values):
    update(folder / 'Contents.json', json.dumps(dict(info=INFO, **values), indent=2).encode())


def image(name, extension, data):
    folder = CATALOG / ('stoat-' + name + '.imageset')
    filename = name + '.' + extension
    update(folder / filename, data)
    source = {'filename': filename, 'idiom': 'universal'}
    props = {}
    if extension == 'svg':
        props['preserves-vector-representation'] = True
    else:
        source['scale'] = '1x'
    metadata(folder, {'images': [source], 'properties': props})


def generate():
    metadata(CATALOG, {})
    icon = ROOT / 'assets/logo/ios/AppIcon.appiconset/stoat-1024.png'
    folder = CATALOG / 'AppIcon.appiconset'
    update(folder / icon.name, icon.read_bytes())
    metadata(folder, {'images': [{'filename': icon.name, 'idiom': 'universal', 'platform': 'ios',
                                  'size': '1024x1024'}]})
    image('stoat', 'png', (ASSETS / 'stoat.png').read_bytes())
    names = {'stoat-stoat.imageset'}
    sprite = (ASSETS / 'icons.js').read_text(encoding='utf-8')
    for name, attributes in re.findall(r'<symbol id="i-([a-z0-9-]+)"(.*?)</symbol>', sprite, re.S):
        if name == 'pair':
            continue
        svg = f'<svg xmlns="http://www.w3.org/2000/svg" width="24" height="24"{attributes}</svg>'
        if name == 'arrow-up':
            svg = svg.replace('stroke-width="2"', 'stroke-width="2.4"')
        if name == 'stop':
            svg = svg.replace('fill="none"', 'fill="currentColor"')
        if name == 'pi':
            active = svg
            for color, value in [('coral', '#f09082'), ('blue', '#4d9abf'), ('gold', '#f1be58')]:
                variable = f'var(--pi-{color}, currentColor)'
                active = active.replace(variable, value)
                svg = svg.replace(variable, 'black')
            image('pi-active', 'svg', active.encode())
            names.add('stoat-pi-active.imageset')
        # Xcode rasterizes alpha masks at the base SVG size. Use equivalent
        # outlined paths for these symbols to retain sharp edges at 2× and 3×.
        outlined = IOS / 'Scripts/Icons' / f'{name}.svg'
        data = outlined.read_bytes() if outlined.exists() else svg.replace('currentColor', 'black').encode()
        image(name, 'svg', data)
        names.add(f'stoat-{name}.imageset')
    if len(names) < 80:
        raise ValueError('Missing Kubai symbols')
    for old in CATALOG.glob('stoat-*.imageset'):
        if old.name not in names:
            shutil.rmtree(old)


if __name__ == '__main__':
    generate()
