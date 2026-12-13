"""Protect the scientific gate against edited values and mislabeled units."""
import csv
import json
from pathlib import Path
import shutil
import sys
import tempfile
import unittest

sys.path.insert(0,str(Path(__file__).resolve().parents[1]))
import compare


class DataGateChecks(unittest.TestCase):
    def test_changed_file_requires_requalification(self):
        with tempfile.TemporaryDirectory() as tmp:
            d=Path(tmp)/'data';shutil.copytree(compare.ROOT/'data',d)
            with (d/'measurements.csv').open('a') as f:f.write('\n')
            with self.assertRaisesRegex(ValueError,'checksum'):compare.validate(d)

    def test_rehashed_wrong_units_or_coordinates_still_fail(self):
        for field,value in [('x_si_unit','Hz'),('temperature_K','320'),('value_si','100000')]:
            with self.subTest(field=field), tempfile.TemporaryDirectory() as tmp:
                d=Path(tmp)/'data';shutil.copytree(compare.ROOT/'data',d)
                with (d/'measurements.csv').open() as f:rows=list(csv.DictReader(f))
                rows[0][field]=value
                with (d/'measurements.csv').open('w',newline='') as f:
                    w=csv.DictWriter(f,fieldnames=list(rows[0]));w.writeheader();w.writerows(rows)
                m=json.loads((d/'manifest.json').read_text())
                m['measurements_sha256']=compare.digest(d/'measurements.csv')
                (d/'manifest.json').write_text(json.dumps(m))
                with self.assertRaises(ValueError):compare.validate(d)


if __name__=='__main__':unittest.main()
