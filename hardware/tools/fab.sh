#!/bin/sh
# JLCPCB fabrication + assembly outputs (KiCad 10 kicad-cli): gerbers/ + drill, <board>-gerbers.zip, bom.csv, cpl.csv
#   hardware/tools/fab.sh            rev A, into hardware/fab/
#   hardware/tools/fab.sh rev-b/obd-b     rev B, into hardware/rev-b/fab/
set -eu
cd "$(dirname "$0")/.."
BOARD=${1:-obd}
PCB=$BOARD.kicad_pcb
OUT=$(dirname "$BOARD")/fab
ZIP=$(basename "$BOARD")-gerbers.zip
rm -rf "$OUT/gerbers" && mkdir -p "$OUT/gerbers"
kicad-cli pcb export gerbers --no-x2 --no-netlist --subtract-soldermask --use-drill-file-origin \
  -l F.Cu,In1.Cu,In2.Cu,B.Cu,F.Paste,B.Paste,F.SilkS,B.SilkS,F.Mask,B.Mask,Edge.Cuts -o "$OUT/gerbers/" "$PCB" >/dev/null
kicad-cli pcb export drill --format excellon --drill-origin plot --excellon-units mm --excellon-separate-th \
  --generate-map --map-format gerberx2 -o "$OUT/gerbers/" "$PCB" >/dev/null
(cd "$OUT/gerbers" && rm -f "../$ZIP" && zip -q -X "../$ZIP" ./*)

# BOM (JLC columns): one line per LCSC part. Group by LCSC alone: JLC rejects two lines with the same part (#105: SW1 RESET + SW2 BOOT)
kicad-cli sch export bom --exclude-dnp --group-by 'LCSC' --ref-range-delimiter '' \
  --fields 'Value,Reference,Footprint,LCSC' --labels 'Comment,Designator,Footprint,LCSC Part #' \
  -o "$OUT/bom.csv" "$BOARD.kicad_sch" >/dev/null
sed -i 's/"[^",:]*:\([^",]*\)"/"\1"/' "$OUT/bom.csv"   # drop the library prefix from Footprint

# CPL (JLC columns): JLC places a part by the centre of its pads, and turns some packages differently from KiCad.
# Rev A's packages were checked in JLC's placement preview, rev B's against EasyEDA's footprints, which JLC uses. Look at the preview again anyway.
python3 - "$PCB" "$OUT/cpl.csv" 2>/dev/null <<'PY'
import csv, sys
import pcbnew
TURN = {"SOIC-": 270, "LQFP-64": 270, "TI_SO-PowerPAD-8": 270, "SOT-23": 180}  # first match wins
board = pcbnew.LoadBoard(sys.argv[1])
origin = board.GetDesignSettings().GetAuxOrigin()
with open(sys.argv[2], "w", newline="") as f:
    w = csv.writer(f, quoting=csv.QUOTE_ALL)
    w.writerow(["Designator", "Mid X", "Mid Y", "Layer", "Rotation"])
    for fp in sorted(board.GetFootprints(), key=lambda fp: fp.GetReference()):
        if fp.IsExcludedFromPosFiles() or fp.IsDNP():
            continue
        boxes = [p.GetBoundingBox() for p in fp.Pads() if p.GetNumber()]
        x = (min(b.GetLeft() for b in boxes) + max(b.GetRight() for b in boxes)) / 2 - origin.x
        y = origin.y - (min(b.GetTop() for b in boxes) + max(b.GetBottom() for b in boxes)) / 2
        name = str(fp.GetFPID().GetLibItemName())
        turn = next((t for k, t in TURN.items() if name.startswith(k)), 0)
        w.writerow([fp.GetReference(), f"{x / 1e6:.4f}mm", f"{y / 1e6:.4f}mm", "Bottom" if fp.IsFlipped() else "Top",
                    f"{(fp.GetOrientationDegrees() + turn) % 360:g}"])
PY
echo "fab outputs in hardware/$OUT"
