import AVFAudio
import Observation
import Speech

@MainActor @Observable
final class Dictation {
    var recording: Bool { request != nil || task != nil }
    var finishing: Bool { request == nil && task != nil }
    private var request: SFSpeechAudioBufferRecognitionRequest?
    private var engine: AVAudioEngine?
    private var task: SFSpeechRecognitionTask?

    func start(chat: Chat) async {
        guard !recording else { return }
        let request = SFSpeechAudioBufferRecognitionRequest()
        self.request = request
        let allowed = await withCheckedContinuation { continuation in
            SFSpeechRecognizer.requestAuthorization { @Sendable status in
                continuation.resume(returning: status == .authorized)
            }
        }
        guard self.request === request else { return }
        let microphone = allowed ? await AVAudioApplication.requestRecordPermission() : false
        guard self.request === request else { return }
        guard microphone else {
            chat.notice = "Allow Microphone and Speech Recognition in Settings to dictate."
            self.request = nil
            return
        }
        guard let recognizer = SFSpeechRecognizer(), recognizer.isAvailable, recognizer.supportsOnDeviceRecognition else {
            chat.notice = "On-device dictation isn’t available for this language."
            self.request = nil
            return
        }
        do {
            let session = AVAudioSession.sharedInstance()
            try session.setCategory(.record, mode: .measurement)
            try session.setActive(true)
            let engine = AVAudioEngine()
            let input = engine.inputNode
            let format = input.outputFormat(forBus: 0)
            guard format.sampleRate > 0 && format.channelCount > 0 else {
                chat.notice = "No microphone available."
                stop()
                return
            }
            request.requiresOnDeviceRecognition = true
            Self.capture(input, format, request)
            self.engine = engine
            try engine.start()
            let prefix = chat.draft.isEmpty ? "" : chat.draft + " "
            task = recognizer.recognitionTask(with: request) { @Sendable [weak self, weak engine] result, error in
                let text = result?.bestTranscription.formattedString
                let done = result?.isFinal == true
                let issue = error?.localizedDescription
                Task { @MainActor in
                    guard let self, let engine, self.engine === engine else { return }
                    if let text { chat.draft = prefix + text }
                    if let issue { chat.notice = issue }
                    if done || issue != nil { self.stop() }
                }
            }
        } catch {
            chat.notice = error.localizedDescription
            stop()
        }
    }

    private nonisolated static func capture(_ input: AVAudioInputNode, _ format: AVAudioFormat,
                                            _ request: SFSpeechAudioBufferRecognitionRequest) {
        input.installTap(onBus: 0, bufferSize: 1024, format: format) { buffer, _ in request.append(buffer) }
    }

    func finish() {
        guard let request, let task else { stop(); return }
        engine?.stop()
        request.endAudio()
        self.request = nil
        task.finish()
    }

    func stop() {
        guard recording else { return }
        request = nil
        engine?.stop()
        engine?.inputNode.removeTap(onBus: 0)
        engine = nil
        task?.cancel()
        task = nil
        try? AVAudioSession.sharedInstance().setActive(false, options: .notifyOthersOnDeactivation)
    }
}
