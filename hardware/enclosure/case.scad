// Two-part case for the board. The car's cable and the remote starter's leave at the bottom, USB-C at the left, and
// the antenna end is kept clear. Four M2 x 12 self-tapping screws from below hold the lid, the board and the base.
// mm; x and y as on the board, z = 0 is the underside.

include <pcb.scad>  // pcb_holes, pcb_parts (generated)

part = "open"; // "base" | "lid" | "closed" | "open" | "clash_base" | "clash_lid" | "clash_halves"

wall = 2.6; floor_t = 2.4; roof = 2.0; r = 5;
x0 = -39; x1 = 39; y0 = -49; y1 = 32.5;   // inside; the space below the board is for bending wires
pcb_z = floor_t + 4;                       // room for the terminals' pins
pcb_top = pcb_z + 1.6;
split = pcb_top + 1.7;                     // through the middle of the USB-C socket
inner_z = pcb_top + max([for (p = pcb_parts) p[5]]) + 0.7;
top = inner_z + roof;
usb_y = 13; usb_w = 13; usb_h = 7.5;       // lets the plug's plastic body into the wall
obd_x = 19.5; start_x = -19.5; cable_d = 7.5;
led_d = 2.4; pin_d = 1.8;

$fn = 48;

module outline(grow) {
  offset(r) offset(-r) translate([x0 - grow, y0 - grow]) square([x1 - x0 + 2 * grow, y1 - y0 + 2 * grow]);
}
module ring(inner, outer) { difference() { outline(outer); outline(inner); } }
function at(ref) = [for (p = pcb_parts) if (p[0] == ref) [p[1], p[2]]][0];

// Cut from both halves, so each prints without supports.
module openings() {
  translate([x0 - wall / 2, usb_y, split]) cube([3 * wall, usb_w, usb_h], center = true);
  translate([obd_x, y0 + wall, split]) rotate([90, 0, 0]) cylinder(d = cable_d, h = 3 * wall);
  // Remote starter: a thin skin to push out when it is fitted.
  translate([start_x, y0 + 1, split]) rotate([90, 0, 0]) cylinder(d = cable_d, h = wall + 0.4);
}

module base() {
  difference() {
    union() {
      linear_extrude(floor_t) outline(wall);
      linear_extrude(split) ring(0, wall);
      linear_extrude(split + 1.5) ring(0.8, 1.8);                       // tongue
      for (h = pcb_holes) translate(h) {
        cylinder(d = 7.5, h = floor_t + 1);
        cylinder(d = 5.2, h = pcb_z);
      }
      for (x = [obd_x, start_x]) translate([x - 4, y0 + 5, 0]) cube([8, 6.5, floor_t + 3.2]);  // cable tie anchors
      // Straps to the car: a cable tie or velcro through each ear.
      for (s = [-1, 1]) translate([s * (x1 + wall + 3.5), -20, 1.5]) cube([9, 22, 3], center = true);
    }
    for (h = pcb_holes) translate([h[0], h[1], -1]) { cylinder(d = 2.4, h = 20); cylinder(d = 4.4, h = 3); }
    for (x = [obd_x, start_x]) translate([x - 5, y0 + 6.25, floor_t]) cube([10, 4, 1.7]);
    for (s = [-1, 1]) translate([s * (x1 + wall + 4.5), -20, 0]) cube([3, 16, 10], center = true);
    openings();
  }
}

module tube(ref, bore, clear) {
  translate([at(ref)[0], at(ref)[1], pcb_top + clear]) cylinder(d = bore + 2.4, h = inner_z - pcb_top - clear + 0.01);
}
module label(txt, x, y, size = 4) {
  translate([x, y, top - 0.5]) linear_extrude(1) text(txt, size = size, halign = "center", valign = "center", font = "DejaVu Sans:style=Bold");
}

module lid() {
  difference() {
    union() {
      translate([0, 0, inner_z]) linear_extrude(roof) outline(wall);
      translate([0, 0, split + 0.01]) linear_extrude(inner_z - split) ring(0, wall);
      for (h = pcb_holes) translate([h[0], h[1], pcb_top + 0.05]) cylinder(d = 5.2, h = inner_z - pcb_top);
      for (d = ["D11", "D12"]) tube(d, led_d, 2.4);
      for (b = ["SW1", "SW2"]) tube(b, pin_d, 2.8);
    }
    translate([0, 0, split]) linear_extrude(1.8) ring(0.6, 2.0);          // groove
    for (h = pcb_holes) translate([h[0], h[1], pcb_top - 1]) cylinder(d = 1.7, h = 10);
    for (d = ["D11", "D12"]) translate([at(d)[0], at(d)[1], 0]) cylinder(d = led_d, h = 50);
    for (b = ["SW1", "SW2"]) translate([at(b)[0], at(b)[1], 0]) cylinder(d = pin_d, h = 50);
    openings();
    label("RESET", at("SW1")[0] + 12, at("SW1")[1], 3);
    label("BOOT", at("SW2")[0] + 11, at("SW2")[1], 3);
    label("OBD", obd_x, y0 + 5);
    label("START", start_x, y0 + 5);
    label("SAAB LINK", 4, -4, 7);
  }
}

module board() {
  translate([0, 0, pcb_z]) {
    color("darkgreen") linear_extrude(1.6) difference() {
      offset(3) square([70, 56], center = true);
      for (h = pcb_holes) translate(h) circle(d = 2.2);
    }
    color("dimgray") for (p = pcb_parts) translate([p[1], p[2], 1.6 + p[5] / 2]) cube([p[3], p[4], p[5]], center = true);
    // Terminal pins under the board.
    color("silver") for (j = ["J1", "J2"]) translate([at(j)[0], -20.4, -1.7]) cube([20, 2, 3.4], center = true);
  }
}

if (part == "base") base();
else if (part == "lid") translate([0, 0, top]) rotate([180, 0, 0]) lid();  // roof down, as printed
else if (part == "closed") { color("silver") base(); color("gainsboro") lid(); }
else if (part == "open") { color("silver") base(); board(); color("gainsboro") translate([0, 0, 40]) lid(); }
// Each of these must be empty.
else if (part == "clash_base") intersection() { base(); translate([0, 0, 0.01]) board(); }
else if (part == "clash_lid") intersection() { lid(); board(); }
else if (part == "clash_halves") intersection() { base(); lid(); }
