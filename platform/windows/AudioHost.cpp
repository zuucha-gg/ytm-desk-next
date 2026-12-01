#define NOMINMAX
#include <windows.h>
#include <audioclient.h>
#include <mfapi.h>
#include <mfidl.h>
#include <mfreadwrite.h>
#include <mmdeviceapi.h>
#include <propvarutil.h>
#include <wrl/client.h>

#include <algorithm>
#include <array>
#include <atomic>
#include <chrono>
#include <cmath>
#include <cstdint>
#include <cstdio>
#include <cstring>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <mutex>
#include <numbers>
#include <sstream>
#include <string>
#include <thread>
#include <vector>

using Microsoft::WRL::ComPtr;
using namespace std::chrono_literals;

namespace {
constexpr DWORD audioStream = MF_SOURCE_READER_FIRST_AUDIO_STREAM;
constexpr std::array<double, 10> frequencies = { 31.25, 62.5, 125, 250, 500, 1000, 2000, 4000, 8000, 16000 };

struct Failure { const char* operation; HRESULT code; };
void check(HRESULT result, const char* operation) {
    if (FAILED(result)) throw Failure{ operation, result };
}

struct Runtime {
    Runtime() {
        check(CoInitializeEx(nullptr, COINIT_MULTITHREADED), "com");
        auto result = MFStartup(MF_VERSION);
        if (FAILED(result)) CoUninitialize();
        check(result, "media-foundation");
    }
    ~Runtime() { MFShutdown(); CoUninitialize(); }
};

struct Equalizer {
    bool enabled = false;
    double preamp = 0;
    std::array<double, 10> gains{};
    double balance = 0;
    bool headroom = false;
};

struct Controls {
    std::atomic<bool> paused{false};
    std::atomic<bool> closed{false};
    std::atomic<long long> seek{-1};
    std::atomic<int> volume{80};
    std::mutex mutex;
    Equalizer eq;
    unsigned revision = 0;
};

void readControls(Controls& state) {
    std::string line;
    while (std::getline(std::cin, line)) {
        std::istringstream input(line);
        std::string command;
        input >> command;
        if (command == "pause") { int value; if (input >> value) state.paused = value != 0; }
        if (command == "seek") { long long value; if (input >> value) state.seek = std::max(0LL, value); }
        if (command == "volume") { int value; if (input >> value) state.volume = std::clamp(value, 0, 100); }
        if (command == "eq") {
            Equalizer eq;
            int enabled;
            if (!(input >> enabled >> eq.preamp)) continue;
            for (auto& gain : eq.gains) input >> gain;
            if (!input) continue;
            int headroom = 0;
            input >> eq.balance >> headroom;
            eq.headroom = headroom != 0;
            eq.enabled = enabled != 0;
            std::lock_guard guard(state.mutex);
            state.eq = eq;
            ++state.revision;
        }
    }
    state.closed = true;
    ExitProcess(0);
}

struct Band {
    double b0 = 1, b1 = 0, b2 = 0, a1 = 0, a2 = 0;
    double z1 = 0, z2 = 0;
    bool active = false;

    void configure(double hz, double gain, unsigned sampleRate) {
        *this = {};
        if (gain == 0 || hz >= sampleRate * 0.5) return;
        const double a = std::pow(10.0, std::clamp(gain, -20.0, 20.0) / 40.0);
        const double theta = 2 * std::numbers::pi * hz / sampleRate;
        const double alpha = std::sin(theta) / (2 * 1.15);
        const double a0 = 1 + alpha / a;
        b0 = (1 + alpha * a) / a0;
        b1 = a1 = -2 * std::cos(theta) / a0;
        b2 = (1 - alpha * a) / a0;
        a2 = (1 - alpha / a) / a0;
        active = true;
    }

    double process(double input) {
        const double output = b0 * input + z1;
        z1 = b1 * input - a1 * output + z2;
        z2 = b2 * input - a2 * output;
        return output;
    }
};

class Dsp {
    std::vector<std::array<Band, 10>> filters;
    unsigned rate, revision = UINT_MAX;
    bool enabled = false;
    double preamp = 1;
    double left = 1, right = 1;

public:
    Dsp(unsigned channels, unsigned rate) : filters(channels), rate(rate) {}

    void reset() { revision = UINT_MAX; }

    void render(float* out, const float* in, unsigned frames, Controls& state) {
        {
            std::lock_guard guard(state.mutex);
            if (revision != state.revision) {
                const auto& eq = state.eq;
                enabled = eq.enabled;
                double gainDb = std::clamp(eq.preamp, -24.0, 24.0);
                if (eq.headroom) {
                    double boost = 0.0;
                    for (size_t i = 0; i < eq.gains.size(); ++i)
                        if (frequencies[i] < rate * 0.5) boost += std::clamp(eq.gains[i], 0.0, 20.0);
                    gainDb = std::min(gainDb, -boost);
                }
                preamp = std::pow(10.0, gainDb / 20.0);
                left = 1.0 - std::clamp(eq.balance, 0.0, 1.0);
                right = 1.0 + std::clamp(eq.balance, -1.0, 0.0);
                for (auto& channel : filters)
                    for (size_t i = 0; i < channel.size(); ++i)
                        channel[i].configure(frequencies[i], eq.gains[i], rate);
                revision = state.revision;
            }
        }
        const double volume = state.volume.load() / 100.0;
        for (unsigned frame = 0; frame < frames; ++frame) {
            for (size_t index = 0; index < filters.size(); ++index) {
                auto& channel = filters[index];
                double value = *in++;
                if (enabled) {
                    value *= preamp;
                    if (filters.size() >= 2) {
                        if (index == 0) value *= left;
                        if (index == 1) value *= right;
                    }
                    for (auto& band : channel)
                        if (band.active) value = band.process(value);
                }
                *out++ = static_cast<float>(std::clamp(value * volume, -1.0, 1.0));
            }
        }
    }
};

std::wstring toWide(const std::string& text) {
    auto count = MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text.data(), static_cast<int>(text.size()), nullptr, 0);
    if (!count) throw Failure{ "source-name", E_INVALIDARG };
    std::wstring result(count, L'\0');
    MultiByteToWideChar(CP_UTF8, MB_ERR_INVALID_CHARS, text.data(), static_cast<int>(text.size()), result.data(), count);
    return result;
}

// Existing offline files use a generic .audio suffix. Supply the resolver
// a file type hint from the container signature without copying the download.
ComPtr<IMFSourceReader> openReader(const std::wstring& name) {
    ComPtr<IMFSourceReader> reader;
    if (std::wstring_view(name).ends_with(L".audio")) {
        std::ifstream file(std::filesystem::path(name), std::ios::binary);
        unsigned char bytes[12]{};
        file.read(reinterpret_cast<char*>(bytes), sizeof(bytes));
        const wchar_t* hint = nullptr;
        if (memcmp(bytes + 4, "ftyp", 4) == 0) hint = L"track.m4a";
        if (bytes[0] == 0x1a && bytes[1] == 0x45 && bytes[2] == 0xdf && bytes[3] == 0xa3) hint = L"track.webm";
        if (hint) {
            ComPtr<IMFByteStream> stream;
            ComPtr<IMFSourceResolver> resolver;
            ComPtr<IUnknown> object;
            ComPtr<IMFMediaSource> source;
            MF_OBJECT_TYPE type = MF_OBJECT_INVALID;
            check(MFCreateFile(MF_ACCESSMODE_READ, MF_OPENMODE_FAIL_IF_NOT_EXIST, MF_FILEFLAGS_NONE,
                name.c_str(), &stream), "open-file");
            check(MFCreateSourceResolver(&resolver), "source-resolver");
            check(resolver->CreateObjectFromByteStream(stream.Get(), hint, MF_RESOLUTION_MEDIASOURCE, nullptr,
                &type, &object), "resolve-file");
            check(object.As(&source), "media-source");
            check(MFCreateSourceReaderFromMediaSource(source.Get(), nullptr, &reader), "open-reader");
            return reader;
        }
    }
    check(MFCreateSourceReaderFromURL(name.c_str(), nullptr, &reader), "open-reader");
    return reader;
}

void seekReader(IMFSourceReader* reader, long long ms) {
    PROPVARIANT value{};
    value.vt = VT_I8;
    value.hVal.QuadPart = std::min(ms, LLONG_MAX / 10000) * 10000;
    check(reader->SetCurrentPosition(GUID_NULL, value), "seek");
}

struct Output {
    ComPtr<IAudioClient> client;
    ComPtr<IAudioRenderClient> render;
    UINT32 capacity = 0;

    Output(unsigned channels, unsigned rate) {
        ComPtr<IMMDeviceEnumerator> devices;
        ComPtr<IMMDevice> device;
        check(CoCreateInstance(__uuidof(MMDeviceEnumerator), nullptr, CLSCTX_ALL, IID_PPV_ARGS(&devices)), "audio-devices");
        check(devices->GetDefaultAudioEndpoint(eRender, eMultimedia, &device), "audio-device");
        check(device->Activate(__uuidof(IAudioClient), CLSCTX_ALL, nullptr,
            reinterpret_cast<void**>(client.GetAddressOf())), "audio-client");
        WAVEFORMATEX format{};
        format.wFormatTag = WAVE_FORMAT_IEEE_FLOAT;
        format.nChannels = static_cast<WORD>(channels);
        format.nSamplesPerSec = rate;
        format.wBitsPerSample = 32;
        format.nBlockAlign = static_cast<WORD>(channels * sizeof(float));
        format.nAvgBytesPerSec = rate * format.nBlockAlign;
        check(client->Initialize(AUDCLNT_SHAREMODE_SHARED,
            AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
            1'800'000, 0, &format, nullptr), "audio-format");
        check(client->GetBufferSize(&capacity), "buffer-size");
        check(client->GetService(IID_PPV_ARGS(&render)), "audio-render");
    }
};

struct Pcm {
    std::vector<float> values;
    size_t consumed = 0;

    unsigned frames(unsigned channels) const {
        return static_cast<unsigned>((values.size() - consumed) / channels);
    }

    void load(IMFSample* sample, unsigned channels, unsigned rate, long long timestamp, long long target) {
        ComPtr<IMFMediaBuffer> buffer;
        check(sample->ConvertToContiguousBuffer(&buffer), "pcm-buffer");
        DWORD length = 0;
        check(buffer->GetCurrentLength(&length), "pcm-length");
        const auto count = length / sizeof(float);
        const auto skip = static_cast<size_t>(std::min<long long>(count / channels,
            std::max(0LL, target * 10000 - timestamp) * rate / 10'000'000)) * channels;
        values.resize(count - skip);
        consumed = 0;
        BYTE* data = nullptr;
        check(buffer->Lock(&data, nullptr, nullptr), "pcm-lock");
        if (!values.empty()) memcpy(values.data(), data + skip * sizeof(float), values.size() * sizeof(float));
        buffer->Unlock();
    }
};

void run(const std::wstring& name, long long start, Controls& controls) {
    Runtime runtime;
    auto reader = openReader(name);
    check(reader->SetStreamSelection(MF_SOURCE_READER_ALL_STREAMS, FALSE), "select-streams");
    check(reader->SetStreamSelection(audioStream, TRUE), "select-audio");
    ComPtr<IMFMediaType> format;
    check(MFCreateMediaType(&format), "media-type");
    check(format->SetGUID(MF_MT_MAJOR_TYPE, MFMediaType_Audio), "audio-type");
    check(format->SetGUID(MF_MT_SUBTYPE, MFAudioFormat_Float), "pcm-type");
    check(reader->SetCurrentMediaType(audioStream, nullptr, format.Get()), "decode-format");
    check(reader->GetCurrentMediaType(audioStream, format.ReleaseAndGetAddressOf()), "read-format");
    UINT32 channels = 0, rate = 0;
    check(format->GetUINT32(MF_MT_AUDIO_NUM_CHANNELS, &channels), "channels");
    check(format->GetUINT32(MF_MT_AUDIO_SAMPLES_PER_SECOND, &rate), "sample-rate");
    if (channels == 0 || channels > 8 || rate < 8000 || rate > 192000) throw Failure{ "pcm-format", E_INVALIDARG };

    PROPVARIANT duration{};
    const auto result = reader->GetPresentationAttribute(MF_SOURCE_READER_MEDIASOURCE, MF_PD_DURATION, &duration);
    const auto length = SUCCEEDED(result) && duration.vt == VT_UI8 ? duration.uhVal.QuadPart / 10000 : 0;
    PropVariantClear(&duration);
    if (length > 0) start = std::min(start, static_cast<long long>(length) - 1);
    if (start > 0) seekReader(reader.Get(), start);

    Output output(channels, rate);
    Dsp dsp(channels, rate);
    Pcm pcm;
    long long submitted = 0;
    bool running = false, ended = false, reported = false;
    auto lastReport = std::chrono::steady_clock::time_point{};
    while (!controls.closed) {
        if (auto target = controls.seek.exchange(-1); target >= 0) {
            if (length > 0) target = std::min(target, static_cast<long long>(length) - 1);
            if (running) check(output.client->Stop(), "stop-output");
            running = false;
            check(output.client->Reset(), "reset-output");
            seekReader(reader.Get(), target);
            pcm = {};
            dsp.reset();
            start = target;
            submitted = 0;
            ended = false;
            reported = false;
        }

        const bool paused = controls.paused.load();
        if (paused && running) {
            check(output.client->Stop(), "pause-output");
            running = false;
            reported = false;
        }
        UINT32 padding = 0;
        check(output.client->GetCurrentPadding(&padding), "audio-padding");
        const auto now = std::chrono::steady_clock::now();
        if (!reported || now - lastReport >= 100ms) {
            const auto position = start + std::max(0LL, submitted - padding) * 1000 / rate;
            std::cout << "state\t" << length << '\t' << position << '\t' << (running ? 1 : 0) << '\n' << std::flush;
            lastReport = now;
            reported = true;
        }
        if (paused) { std::this_thread::sleep_for(12ms); continue; }
        if (ended && pcm.frames(channels) == 0 && padding == 0) {
            if (running) output.client->Stop();
            if (submitted == 0 && start == 0) throw Failure{ "empty-audio", E_FAIL };
            std::cout << "end\n" << std::flush;
            return;
        }
        auto available = output.capacity - padding;
        if (available == 0 || (ended && pcm.frames(channels) == 0)) {
            std::this_thread::sleep_for(8ms);
            continue;
        }
        if (pcm.frames(channels) == 0 && !ended) {
            DWORD flags = 0;
            LONGLONG timestamp = 0;
            ComPtr<IMFSample> sample;
            check(reader->ReadSample(audioStream, 0, nullptr, &flags, &timestamp, &sample), "read-audio");
            if (flags & (MF_SOURCE_READERF_ERROR | MF_SOURCE_READERF_CURRENTMEDIATYPECHANGED))
                throw Failure{ "stream-format", E_FAIL };
            ended = (flags & MF_SOURCE_READERF_ENDOFSTREAM) != 0;
            if (sample) pcm.load(sample.Get(), channels, rate, timestamp, start);
        }
        if (const auto frames = std::min(available, pcm.frames(channels)); frames > 0) {
            BYTE* data = nullptr;
            check(output.render->GetBuffer(frames, &data), "render-buffer");
            dsp.render(reinterpret_cast<float*>(data), pcm.values.data() + pcm.consumed, frames, controls);
            check(output.render->ReleaseBuffer(frames, 0), "submit-audio");
            pcm.consumed += frames * channels;
            submitted += frames;
            if (!running) {
                check(output.client->Start(), "start-output");
                running = true;
                reported = false;
            }
        } else if (padding > 0 && !running) {
            check(output.client->Start(), "resume-output");
            running = true;
            reported = false;
        }
    }
}
} // namespace

int main() {
    static Controls controls;
    std::string line;
    if (!std::getline(std::cin, line)) return 1;
    const auto first = line.find('\t');
    const auto second = first == std::string::npos ? first : line.find('\t', first + 1);
    if (second == std::string::npos) return 1;
    try {
        const auto start = std::max(0LL, std::stoll(line.substr(0, first)));
        controls.volume = std::clamp(std::stoi(line.substr(first + 1, second - first - 1)), 0, 100);
        const auto name = toWide(line.substr(second + 1));
        std::thread(readControls, std::ref(controls)).detach();
        run(name, start, controls);
        ExitProcess(0);
    } catch (const Failure& error) {
        std::cout << "error\t" << error.operation << '\t' << std::hex << static_cast<unsigned>(error.code) << '\n' << std::flush;
    } catch (...) {
        std::cout << "error\tplayer\n" << std::flush;
    }
    ExitProcess(1);
}
