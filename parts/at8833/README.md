# at8833: the Robotics module, its TT motors and its servo

The Kode Robotics module (KDROB001) as an esp-emu virtual part: its dual
H-bridge, an AT8833 (a DRV8833 pin for pin), with a yellow TT gear motor
(1:48) on each output and an SG90 micro servo on J402. It does what the Kode Robotics SDK
(`kode-robotics-sdk`, `robotics_bsp.h`) asks of the module.

## What it models

| What | How |
|---|---|
| Being found | SCL, SDA and nFAULT held high: the module's pull-ups (R401, R402, R501), the fingerprint the SDK reads; the bridge's inputs are left to the P4's pull-downs, as the AT8833's own 100 k leaves them |
| The bridge | each channel follows its two inputs as the DRV8833's truth table has it, a PWM on an input (LEDC or MCPWM) taken as its duty: IN1 high and IN2 low forward, the other way reverse, both low coast, both high brake; one input held high and a PWM on the other (slow decay) drives with what the PWM leaves high. nSLEEP low: both coast. Released, nSLEEP is R502's, high |
| The motors | a TT gear motor turns at about 200 rpm on the Dot's 5 V with nothing on its shaft, in proportion to its drive; it gets there in about 0.1 s, a brake stops it in a few hundredths and coasting takes about half a second |
| The servo | the SERVO line's pulses, 20 ms apart: 500 us is 0 degrees and 2500 us 180 (the SDK's default range); an SG90 turns there at up to 600 degrees a second (0.1 s for 60, its datasheet at 4.8 V), speeding up and slowing down as its geared motor and its controller do (8000 degrees/s², the last degrees slower), without overshooting, and stops at its stops, 0 and 180. With no pulses it goes limp where it was; before the first it is at 90 |

Its state says, for each channel (`a`, `b`), what it does (`coast`,
`forward`, `reverse`, `brake`), its drive in per cent (`a_drive`) and its
motor's speed (`a_rpm`, signed), and whether the bridge is `awake`. The 3D
bench turns the wheels at that speed. For the servo it says `servo`
(`holding` while pulses come, `limp`), `servo_angle` in degrees and
`servo_pulse` in microseconds; the bench turns the servo's horn.

## What it does not model

- A load: the wheels turn in the air, at the no-load speed.
- The chopper's current limit, over-current and over-temperature: nFAULT
  stays high.
- A stepper on both bridges: its coils are two channels like any other.
- A load on the servo: it turns as it would in the air.
- The module's free lines: other parts plug into them.

## Build it

With Rust and its WebAssembly target, in this folder:

```sh
cargo test
cargo build --release --target wasm32-unknown-unknown
cp target/wasm32-unknown-unknown/release/at8833.wasm .
```
