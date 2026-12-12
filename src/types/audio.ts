export type AudioChannel = "mic" | "loopback";

export type CaptureMode =
  | "dual"
  | "processLoopback"
  | "systemLoopback"
  | "micOnly";

export interface AudioDeviceInfo {
  id: string;
  name: string;
  isDefault: boolean;
  isInput: boolean;
  sampleRate: number;
  channels: number;
}

export interface AudioProcessInfo {
  pid: number;
  name: string;
  displayName: string;
  isActive: boolean;
}

export interface AudioDevicesSnapshot {
  inputs: AudioDeviceInfo[];
  outputs: AudioDeviceInfo[];
  processes: AudioProcessInfo[];
}

export interface CaptureConfig {
  mode: CaptureMode;
  micDeviceId: string | null;
  loopbackDeviceId: string | null;
  targetPid: number | null;
  includeMicWithProcess: boolean;
}

export interface AudioLevelsEvent {
  micRms: number;
  micPeak: number;
  loopbackRms: number;
  loopbackPeak: number;
  crossEchoDetected: boolean;
}

export interface AudioDeviceChangeEvent {
  kind: string;
  message: string;
  deviceId: string | null;
}

export interface AudioCaptureStatus {
  active: boolean;
  mode: CaptureMode;
  micDeviceName: string | null;
  loopbackLabel: string | null;
  hotSwapCount: number;
  crossEchoDetected: boolean;
}

export interface WavTestReport {
  micWavPath: string | null;
  loopbackWavPath: string | null;
  micSamples: number;
  loopbackSamples: number;
  micDurationMs: number;
  loopbackDurationMs: number;
  micPeak: number;
  loopbackPeak: number;
  sampleRate: number;
}
