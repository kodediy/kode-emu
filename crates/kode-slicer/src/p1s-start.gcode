; How a P1S gets ready. The order of the steps follows CaosMaker's start for the P1S, MIT, see NOTICE.md
G90
M17 X1.2 Y1.2 Z0.75
M220 S100
M221 S100
M73.2 R1.0
M204 S10000
G29.1 Z0
M106 P1 S0
M106 P2 S0
M106 P3 S0
M710 A1 S255
; The bed warms up, and the nozzle only as far as it does not drip
M1002 gcode_claim_action : 2
M140 S{bed}
M104 S140
M190 S{bed}
M1002 gcode_claim_action : 7
M109 S140
G29.2 S1
; It feels the bed where the pieces go, if the person asked for it, and if not it only goes home
M1002 judge_flag g29_before_print_flag
M622 J1
M1002 gcode_claim_action : 1
G29 A X{x} Y{y} I{wide} J{deep}
M400
M500
M623
M1002 judge_flag g29_before_print_flag
M622 J0
M1002 gcode_claim_action : 13
G28
M623
G29.2 S1
; The plastic: with an AMS it cuts the one inside and brings the chosen one
M1002 gcode_claim_action : 4
G1 Z10 F1200
M620 M
M620 S0A
G1 X65 Y265 F12000
M109 S250
G92 E0
M83
G1 E-15 F200
G1 X120 F12000
G1 X20 Y50 F12000
G1 Y-3
T0
G1 X65 Y265 F12000
M621 S0A
M620.1 E F{feed} T240
M412 S1
; At the back chute, what was inside comes out
G1 X65 Y265 F8000
M1002 gcode_claim_action : 7
M109 S250
M1002 gcode_claim_action : 14
M83
G92 E0
G1 E50 F200
M400
G92 E0
G1 E-1 F300
M104 S{cool}
M106 P1 S255
M400 S8
; It shakes off the drop and wipes itself
G1 X70 F9000
G1 X76 F15000
G1 X65 F15000
G1 X76 F15000
G1 X65 F15000
G1 X80 F6000
G1 X95 F15000
G1 X80 F15000
G1 X165 F15000
M400
G1 X65 Y230 F18000
G1 Y264 F6000
G1 X100 F18000
G1 X60 Y265
G1 X100 F5000
G1 X70 Y263 F15000
G1 X100 F5000
G1 X70 Y262 F15000
G1 X100 F5000
G1 X65 Y264 F15000
M400
M106 P1 S0
M975 S1
G28 X Y
; A line at the front edge, so that the plastic is there when it begins
T1000
G90
M83
G1 X18 Y1 Z0.8 F18000
M1002 gcode_claim_action : 7
M109 S{nozzle}
G1 Z0.2 F1200
G1 E3 F300
G1 X128 E8 F1500
M400
; The textured plate, which is the one it comes with, asks for a hair less
G29.1 Z-0.04
M106 P3 S180
M1002 gcode_claim_action : 0
