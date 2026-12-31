// Records the Mac's own microphone, untouched: `rec OUT.f32 [SECONDS]`. Ends on a byte in its input.
import AVFoundation
import CoreAudio
let args = CommandLine.arguments
func say(_ s: String) { print(s); fflush(stdout) }
let seen = DispatchSemaphore(value: 0)
var ok = false
AVCaptureDevice.requestAccess(for: .audio) { ok = $0; seen.signal() }
seen.wait()
if !ok { say("REC denied"); exit(2) }
let mics = AVCaptureDevice.DiscoverySession(deviceTypes: [.microphone, .external], mediaType: .audio, position: .unspecified).devices
for m in mics { say("REC mic \(m.localizedName) \(m.uniqueID)") }
guard let mic = mics.first(where: { $0.uniqueID.hasPrefix("BuiltIn") }) else { say("REC no mic"); exit(3) }
func id(_ uid: String) -> AudioDeviceID {
    var a = AudioObjectPropertyAddress(mSelector: kAudioHardwarePropertyTranslateUIDToDevice, mScope: kAudioObjectPropertyScopeGlobal, mElement: 0)
    var u = uid as CFString, d = AudioDeviceID(0), n = UInt32(MemoryLayout<AudioDeviceID>.size)
    withUnsafeMutablePointer(to: &u) { _ = AudioObjectGetPropertyData(AudioObjectID(kAudioObjectSystemObject), &a, UInt32(MemoryLayout<CFString>.size), $0, &n, &d) }
    return d
}
func get(_ d: AudioDeviceID, _ s: AudioObjectPropertySelector) -> Float32 {
    var a = AudioObjectPropertyAddress(mSelector: s, mScope: kAudioDevicePropertyScopeInput, mElement: 0)
    var v = Float32(-1), n = UInt32(4)
    AudioObjectGetPropertyData(d, &a, 0, nil, &n, &v); return v
}
var dev = id(mic.uniqueID)
say("REC using \(mic.localizedName), volume \(get(dev, kAudioDevicePropertyVolumeScalar)) = \(get(dev, kAudioDevicePropertyVolumeDecibels)) dB")
let engine = AVAudioEngine()
let input = engine.inputNode
AudioUnitSetProperty(input.audioUnit!, kAudioOutputUnitProperty_CurrentDevice, kAudioUnitScope_Global, 0, &dev, UInt32(MemoryLayout<AudioDeviceID>.size))
let f = input.inputFormat(forBus: 0)
say("REC format \(f.sampleRate) Hz \(f.channelCount) channels, voice processing \(input.isVoiceProcessingEnabled), mode \(AVCaptureDevice.preferredMicrophoneMode.rawValue)")
FileManager.default.createFile(atPath: args[1], contents: nil)
let file = FileHandle(forWritingAtPath: args[1])!
var peak: Float = 0, count = 0
let lock = NSLock()
input.installTap(onBus: 0, bufferSize: 4800, format: f) { b, _ in
    lock.lock(); defer { lock.unlock() }
    let p = b.floatChannelData![0], n = Int(b.frameLength)
    for i in 0..<n { peak = max(peak, abs(p[i])) }
    count += n
    file.write(Data(bytes: p, count: n * 4))
}
engine.prepare()
do { try engine.start() } catch { say("REC \(error)"); exit(4) }
say("REC on")
if args.count > 2 { Thread.sleep(forTimeInterval: Double(args[2])!) } else { _ = readLine() }
engine.stop()
lock.lock(); try? file.close(); lock.unlock()
say("REC off \(count) samples, peak \(peak)")
