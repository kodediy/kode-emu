; How an A1 and an A1 mini get ready. Written for Kode Emu on the steps of Kiri:Moto's A1, MIT, see NOTICE.md
M1002 gcode_claim_action : 2
M1002 set_filament_type:{plastic}
M140 S{bed}
M104 S140
G392 S0
M17
M630 S0 P0
G90
M83
M220 S100
M221 S100
M73.2 R1.0
M204 S6000
M982.2 S1
M975 S1
M106 P1 S0
; Away from whatever it may be touching, with little force, and home
M1002 gcode_claim_action : 13
G91
M17 Z0.3
G380 S2 Z10 F1200
G380 S3 Z-6 F1200
G1 Z5 F1200
G90
M17 X{currentx} Y{currenty} Z{currentz}
G28 X Y
G1 X{homex} Y{homey} F6000
M400
G28 Z P0 T300
M211 S
M211 X0 Y0 Z0
G1 Z5 F1200
M1002 judge_flag build_plate_detect_flag
M622 S1
G39.4
G90
G1 Z5 F1200
M623
; The plastic, over the wiper at the left: with an AMS it brings the chosen one
G1 X{near} F18000
G1 X{wiper} F3000
M620 M
M620 S0A
M1002 gcode_claim_action : 4
M400
M1002 set_filament_type:UNKNOWN
M109 S{nozzle}
M104 S250
M400
T0
G1 X{wiper} F3000
M400
M620.1 E F{feed} T240
M1002 set_filament_type:{plastic}
M621 S0A
M412 S1
; What was inside comes out
M1002 gcode_claim_action : 7
M109 S250
G92 E0
G1 E50 F200
M400
M104 S{cool}
M106 P1 S178
G92 E0
G1 E5 F200
G1 E-0.5 F300
G1 X{near} F18000
G1 X{wiper} F3000
G1 X{near} F18000
G1 X{wiper} F3000
M400
; Cold enough not to drip, and wiped again, so that it can feel the plate
M1002 gcode_claim_action : 14
M104 S140
M106 P1 S255
M109 S140
G1 X{near} F18000
G1 X{wiper} F3000
G1 X{near} F18000
G1 X{wiper} F3000
G1 X{near} F18000
M400
M106 P1 S0
M211 R
; It feels the plate where the pieces go, if the person asked for it, and if not it only goes home
M190 S{bed}
G29.2 S1
M1002 judge_flag g29_before_print_flag
M622 J1
M1002 gcode_claim_action : 1
G29 A1 X{x} Y{y} I{wide} J{deep}
M400
M500
M623
M1002 judge_flag g29_before_print_flag
M622 J0
M1002 gcode_claim_action : 13
G28
M623
; A line in front of the plate, so that the plastic is there when it begins
M211 S
M211 X0 Y0 Z0
T1000
G90
M83
G1 Z5 F1200
G1 X{near} F18000
G1 X{wiper} F3000
M1002 gcode_claim_action : 7
M109 S{nozzle}
G1 X{near} F18000
G1 X{linex} Y{liney} F18000
G1 Z0.3 F1200
G92 E0
G1 X{thick} E8 F900
G1 X{thin} E1.9 F1500
M400
G1 Z1 F1200
G1 X{mid} Y5 F12000
M211 R
; The textured plate, which is the one it comes with, asks for a hair less
G29.1 Z-0.02
M1007 S1
M1002 gcode_claim_action : 0
