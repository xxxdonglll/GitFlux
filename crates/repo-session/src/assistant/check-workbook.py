"""Reopen the result independently of model code. Reject loss of shared data."""
import io
import json
import zipfile
from collections import Counter
import openpyxl

def inspect(data):
    with zipfile.ZipFile(io.BytesIO(data)) as z:
        assert len(z.namelist()) == len(set(z.namelist())), "Duplicate ZIP entry"
        assert sum(e.file_size for e in z.infolist()) <= 192 * 1024**2, "Workbook too large"
        assert z.testzip() is None, "Damaged workbook"
        parts = {n for n in z.namelist() if n.startswith(
            ("xl/media/", "xl/drawings/", "xl/embeddings/", "xl/externalLinks/",
             "xl/charts/", "xl/pivot", "xl/vba", "customXml/"))}
    book = openpyxl.load_workbook(io.BytesIO(data), data_only=False)
    tables = {}
    for sheet in book:
        cells = {}
        styles = {}
        for cell in sheet._cells.values():
            if cell.value is not None or cell.has_style:
                if cell.style_id not in styles:
                    styles[cell.style_id] = (cell.number_format, str(cell.font), str(cell.fill),
                        str(cell.border), str(cell.alignment), str(cell.protection))
                cells[cell.coordinate] = (str(cell.value), cell.data_type, styles[cell.style_id],
                    getattr(cell.comment, "text", None), getattr(cell.hyperlink, "target", None))
        tables[sheet.title] = (cells, set(map(str, sheet.merged_cells.ranges)), sheet.sheet_state)
    return tables, parts

versions = [inspect(data) if data is not None else None for data in (base, left, right)]
books = [book for book in versions if book is not None]
merged, parts = inspect(candidate)
assert merged, "No worksheets"
assert set.intersection(*(p for _, p in books)) <= parts <= set.union(*(p for _, p in books)), "Lost or added embedded objects"
common = set.intersection(*(set(b) for b, _ in books))
assert common <= merged.keys(), "Missing common sheet"
# The application supplies the proposed locations as data, separately from
# the model's verification code. Only require exact coordinates on stable grids.
locations = set(json.loads(points)) if "points" in globals() else None
for name in common:
    src = [b[name] for b, _ in books]
    cells, ranges, state = merged[name]
    assert set.intersection(*(r for _, r, _ in src)) <= ranges, "Lost merged cells"
    if len({v for _, _, v in src}) == 1:
        assert state == src[0][2], "Changed sheet visibility"
    if all(s == src[0] for s in src):
        assert merged[name] == src[0], "Changed untouched sheet " + name
    # With a stable grid, compare at the original coordinates. A multiset
    # alone misses swapped values and one-sided updates lost in a conflict.
    if len(src) == 3 and all(c.keys() == src[0][0].keys() for c, _, _ in src):
        for key in src[0][0]:
            old, a, b = (c[key] for c, _, _ in src)
            assert key in cells, "Missing cell " + name + "!" + key
            value = cells[key]
            if locations is not None and a != b and old not in (a, b):
                assert name + "!" + key in locations, "Missing decision for " + name + "!" + key
            # Value and type are a pair. Styles, comments and links can
            # change independently on the other side.
            for field in (slice(0, 2), 2, 3, 4):
                if a[field] == b[field] or old[field] in (a[field], b[field]):
                    expected = b[field] if a[field] == old[field] else a[field]
                    assert value[field] == expected, "Lost change at " + name + "!" + key
    # Compare multisets to tolerate reordered rows and inserted records.
    shared = Counter(src[0][0].values())
    for other, _, _ in src[1:]:
        shared &= Counter(other.values())
    assert not (shared - Counter(cells.values())), "Lost shared values, styles or formulas in " + name
# A second, local coordinate-level preview complements the model's record-level
# explanation. Never use coordinates alone to decide how records should merge.
print("Sheet / cell    base | left | right -> result")
seen = 0
for name in sorted(common):
    snapshots = [b[0][name][0] if b else {} for b in versions] + [merged[name][0]]
    for key in sorted(set().union(*snapshots)):
        values = [cells.get(key) for cells in snapshots]
        present = [v for v, b in zip(values, versions) if b]
        if all(v == values[-1] for v in present):
            continue
        seen += 1
        if seen <= 100:
            formatted = [(repr(v[0])[:64] if v else "∅") for v in values]
            print(name, key, " | ".join(formatted[:-1]), "->", formatted[-1])
if seen > 100:
    print("…", seen - 100)
for name, (cells, _, _) in merged.items():
    print(name, len(cells), "cells", sum(v[1] == "f" for v in cells.values()), "formulas")
result = b"GF-xlsx"
