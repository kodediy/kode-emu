; How an A1 and an A1 mini finish. Written for Kode Emu on the steps of Kiri:Moto's A1, MIT, see NOTICE.md
M400
G92 E0
G1 E-0.8 F1800
G1 Z{clear} F900
M140 S0
M106 P1 S0
M211 S
M211 X0 Y0 Z0
G1 X{near} F18000
M1002 judge_flag timelapse_record_flag
M622 J1
M400 P100
M991 S0 P-1
M623
G1 X{wiper} F3000
G1 X{near} F18000
G1 X{wiper} F3000
M400
M104 S0
M17 Z0.4
G1 Z{low} F600
M400 P100
M17 R
G1 Y{show} F3600
M400
M211 R
G29.1 Z0
M220 S100
M201.2 K1.0
M73.2 R1.0
M1002 set_gcode_claim_speed_level : 0
M18 X Y Z
