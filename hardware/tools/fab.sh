#!/bin/sh
# JLCPCB fabrication + assembly outputs into hardware/fab/ (KiCad 10 kicad-cli).
#   hardware/tools/fab.sh            -> gerbers/ + drill, obd-gerbers.zip, bom.csv, cpl.csv
set -eu
cd "$(dirname "$0")/.."
PCB=obd.kicad_pcb
OUT=fab
rm -rf "$OUT/gerbers" && mkdir -p "$OUT/gerbers"
kicad-cli pcb export gerbers --no-x2 --no-netlist --subtract-soldermask --use-drill-file-origin \
  -l F.Cu,In1.Cu,In2.Cu,B.Cu,F.Paste,B.Paste,F.SilkS,B.SilkS,F.Mask,B.Mask,Edge.Cuts -o "$OUT/gerbers/" "$PCB" >/dev/null
kicad-cli pcb export drill --format excellon --drill-origin plot --excellon-units mm --excellon-separate-th \
  --generate-map --map-format gerberx2 -o "$OUT/gerbers/" "$PCB" >/dev/null
(cd "$OUT/gerbers" && rm -f ../obd-gerbers.zip && zip -q -X ../obd-gerbers.zip ./*)

# BOM (JLC columns): one line per LCSC part. Group by LCSC alone: JLC rejects two lines with the same part (#105: SW1 RESET + SW2 BOOT)
kicad-cli sch export bom --exclude-dnp --group-by 'LCSC' --ref-range-delimiter '' \
  --fields 'Value,Reference,Footprint,LCSC' --labels 'Comment,Designator,Footprint,LCSC Part #' \
  -o "$OUT/bom.csv" obd.kicad_sch >/dev/null
sed -i 's/"[^",:]*:\([^",]*\)"/"\1"/' "$OUT/bom.csv"   # drop the library prefix from Footprint

# CPL (JLC columns): Designator, Mid X, Mid Y, Layer, Rotation
kicad-cli pcb export pos --format csv --units mm --use-drill-file-origin --exclude-dnp -o "$OUT/pos.csv" "$PCB" >/dev/null
python3 - "$OUT/pos.csv" "$OUT/cpl.csv" <<'PY'
import csv, sys
rows = list(csv.DictReader(open(sys.argv[1])))
with open(sys.argv[2], "w", newline="") as f:
    w = csv.writer(f, quoting=csv.QUOTE_ALL)
    w.writerow(["Designator", "Mid X", "Mid Y", "Layer", "Rotation"])
    for r in rows:
        w.writerow([r["Ref"], f'{float(r["PosX"]):.4f}mm', f'{float(r["PosY"]):.4f}mm',
                    "Top" if r["Side"] == "top" else "Bottom", f'{float(r["Rot"]) % 360:g}'])
PY
rm "$OUT/pos.csv"
echo "fab outputs in hardware/$OUT"
