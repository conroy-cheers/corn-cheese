"""Extract measured colored markers, never the black regression lines.

Requires the privately downloaded Sharma thesis. See README for reproduction.
The two source pages are rendered locally; no source artwork is distributed.
"""
import argparse
import csv
import hashlib
import json
from pathlib import Path
import subprocess

import numpy as np
from PIL import Image

ROOT = Path(__file__).resolve().parent


def sha(path):
    return hashlib.sha256(Path(path).read_bytes()).hexdigest()


def extract(pdf, output):
    output.mkdir(parents=True, exist_ok=True)
    configs = json.loads((ROOT / 'data/calibration.json').read_text())
    records = []
    for c in configs['figures']:
        prefix = output / c['id']
        subprocess.run(['pdftoppm', '-f', str(c['pdf_page']), '-l', str(c['pdf_page']),
                        '-scale-to', '2200', '-png', '-singlefile', str(pdf), str(prefix)],
                       check=True, capture_output=True)
        im = Image.open(prefix.with_suffix('.png')).convert('RGB')
        if c['rotate_clockwise']:
            im = im.transpose(Image.Transpose.ROTATE_270)
        im.save(prefix.with_suffix('.png'))
        a = np.asarray(im).astype(float)
        r, g, b = a.transpose(2, 0, 1)
        masks = {'blue': (b > 1.25*r) & (b > 1.1*g) & (b > 80),
                 'red': (r > 1.5*g) & (r > 1.4*b) & (r > 100),
                 'green': (g > 1.10*r) & (g > 1.3*b) & (g > 90) & (r < 165),
                 'light_green': (g > 1.10*r) & (g > 1.15*b) & (r >= 170) & (r < 210)}
        x0, x1, y0, y1 = c['axes_pixels']  # top-left origin
        lx0, lx1, ly0, ly1 = c['axes_log10']  # y bottom, top
        for series in c['series']:
            for j, guess in enumerate(c['marker_x_pixels']):
                yy, xx = np.where(masks[series['color']])
                ok = (abs(xx-guess) <= c['window_half_width']) & (yy > c['marker_y_range'][0]) & (yy < c['marker_y_range'][1])
                if 'marker_y_pixels' in series:
                    ok &= abs(yy-series['marker_y_pixels'][j]) <= 15
                xx, yy = xx[ok], yy[ok]
                if len(xx) < 10:
                    raise ValueError(f'Missing marker: {c["id"]}/{series["id"]}/{j}')
                # Bounding-box center resists regression lines bisecting colored symbols.
                px, py = (float(xx.min()+xx.max())/2, float(yy.min()+yy.max())/2)
                x = 10**(lx0+(px-x0)/(x1-x0)*(lx1-lx0))
                value = 10**(ly0+(y1-py)/(y1-y0)*(ly1-ly0))
                strain = series.get('strain', '')
                rate = c.get('rates', [])[j] if c['protocol'] == 'biaxial_startup' else ''
                records.append(dict(dataset=c['id'], curve=series['id'] if rate == '' else f'rate_{rate:g}',
                                    observable=series['observable'], temperature_K=c['temperature_K'],
                                    x_original=x, x_unit=c['x_unit'], x_si=x*2*np.pi if rate == '' else rate,
                                    x_si_unit='rad/s' if rate == '' else '1/s', strain=strain,
                                    time_s='' if rate == '' else strain/rate,
                                    value_si=value, value_unit=series['unit'],
                                    px=px, py=py, digitization_log_half_width=3/(y1-y0)*(ly1-ly0),
                                    experimental_sd='', replicate_count=c['replicate_count']))
        # Overlay is private QA only: redrawing markers at their recorded centers.
        import matplotlib.pyplot as plt
        fig, ax = plt.subplots(figsize=(12, 9))
        ax.imshow(im)
        pts = [p for p in records if p['dataset'] == c['id']]
        ax.scatter([p['px'] for p in pts], [p['py'] for p in pts], s=90,
                   facecolors='none', edgecolors='magenta', linewidths=0.8)
        ax.axis('off'); fig.tight_layout(); fig.savefig(output / (c['id']+'-overlay.png'), dpi=180); plt.close(fig)
    path = output / 'measurements.csv'
    with path.open('w', newline='') as f:
        w = csv.DictWriter(f, fieldnames=list(records[0])); w.writeheader(); w.writerows(records)
    (output/'extraction.json').write_text(json.dumps({'source_sha256':sha(pdf),
        'calibration_sha256':sha(ROOT/'data/calibration.json'), 'csv_sha256':sha(path),
        'method':'colored experimental marker bounding-box centers; 3 pixel sensitivity, not experimental uncertainty',
        'points':len(records)}, indent=2)+'\n')
    print(f'Extracted {len(records)} experimental markers; inspect BOTH overlays before accepting.')


if __name__ == '__main__':
    p = argparse.ArgumentParser(); p.add_argument('pdf', type=Path); p.add_argument('output', type=Path)
    a = p.parse_args(); extract(a.pdf, a.output)
