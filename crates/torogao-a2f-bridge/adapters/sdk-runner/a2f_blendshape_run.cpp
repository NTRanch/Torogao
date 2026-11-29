// a2f_blendshape_run.cpp — Gate 1 custom runner (estate-authored).
//
// Runs the Audio2Face-3D SDK regression blendshape-solve executor
// bundle OFFLINE on a 16 kHz mono WAV and writes the captured
// blendshape weights as frame-major JSON in the exact shape the
// torogao-a2f-bridge importer accepts:
//   { "fps": 30, "blendshapeNames": [...], "weights": [[...], ...] }
//
// Why this exists: the stock executor sample drives the geometry
// executor and discards its results; the blendshape weights live
// behind IBlendshapeExecutor's results callbacks, so they must be
// captured explicitly (host or device path, per GetResultType()).
//
// Usage:
//   a2f_blendshape_run --bundle <model.json> --audio <wav16k>
//                      --names <names.txt> --out <weights.json>
//                      [--fps-num 30] [--fps-den 1] [--gpu-solver]
//
// names.txt: one blendshape name per line, in solver weight order
// (from bs_skin.npz poseNames). A leading "neutral" line is dropped
// when the executor reports one fewer weight than names.

#include "audio2face/audio2face.h"
#include "audio2x/executor.h"
#include "audio2x/tensor_float.h"

#include <cuda_runtime_api.h>

#include <cstdint>
#include <cstdio>
#include <cstring>
#include <fstream>
#include <iostream>
#include <memory>
#include <string>
#include <vector>

namespace {

[[noreturn]] void die(const std::string& msg) {
    std::cerr << "ERROR: " << msg << std::endl;
    std::exit(1);
}

void check(std::error_code ec, const char* what) {
    if (ec) die(std::string(what) + ": " + ec.message());
}

struct Destroyer {
    template <typename T> void operator()(T* obj) const { obj->Destroy(); }
};
template <typename T> using UniquePtr = std::unique_ptr<T, Destroyer>;
template <typename T> UniquePtr<T> toUnique(T* p) { return UniquePtr<T>(p); }

// Minimal RIFF WAV reader: PCM16 mono 16 kHz only (the A2F input
// contract, and exactly what the Gate 1 TTS script writes).
std::vector<float> readWav16kMono(const std::string& path) {
    std::ifstream in(path, std::ios::binary);
    if (!in) die("cannot open audio file: " + path);
    std::vector<char> buf((std::istreambuf_iterator<char>(in)),
                          std::istreambuf_iterator<char>());
    auto u32 = [&](std::size_t off) {
        std::uint32_t v;
        std::memcpy(&v, buf.data() + off, 4);
        return v;
    };
    auto u16 = [&](std::size_t off) {
        std::uint16_t v;
        std::memcpy(&v, buf.data() + off, 2);
        return v;
    };
    if (buf.size() < 44 || std::memcmp(buf.data(), "RIFF", 4) != 0 ||
        std::memcmp(buf.data() + 8, "WAVE", 4) != 0)
        die("not a RIFF/WAVE file: " + path);
    std::uint16_t format = 0, channels = 0, bits = 0;
    std::uint32_t rate = 0;
    std::size_t dataOff = 0, dataLen = 0;
    for (std::size_t off = 12; off + 8 <= buf.size();) {
        std::uint32_t len = u32(off + 4);
        if (std::memcmp(buf.data() + off, "fmt ", 4) == 0) {
            format = u16(off + 8);
            channels = u16(off + 10);
            rate = u32(off + 12);
            bits = u16(off + 22);
        } else if (std::memcmp(buf.data() + off, "data", 4) == 0) {
            dataOff = off + 8;
            dataLen = len;
            break;
        }
        off += 8 + len + (len & 1);
    }
    if (format != 1 || channels != 1 || rate != 16000 || bits != 16)
        die("WAV must be PCM16 mono 16 kHz (got format=" +
            std::to_string(format) + " channels=" + std::to_string(channels) +
            " rate=" + std::to_string(rate) + " bits=" + std::to_string(bits) +
            ")");
    if (dataOff == 0 || dataOff + dataLen > buf.size())
        die("WAV data chunk missing/truncated");
    const std::size_t n = dataLen / 2;
    std::vector<float> out(n);
    for (std::size_t i = 0; i < n; ++i) {
        std::int16_t s;
        std::memcpy(&s, buf.data() + dataOff + 2 * i, 2);
        out[i] = static_cast<float>(s) / 32768.0f;
    }
    return out;
}

std::vector<std::string> readNames(const std::string& path) {
    std::ifstream in(path);
    if (!in) die("cannot open names file: " + path);
    std::vector<std::string> names;
    std::string line;
    while (std::getline(in, line)) {
        if (!line.empty() && line.back() == '\r') line.pop_back();
        if (!line.empty()) names.push_back(line);
    }
    return names;
}

struct A2FDestroyer { template <typename T> void operator()(T *obj) const { obj->Destroy(); } };

struct Capture {
    std::vector<std::vector<float>> frames;
    std::vector<std::int64_t> timestamps;
    std::unique_ptr<nva2x::IHostTensorFloat, A2FDestroyer> pinned;  // device path staging
    nva2x::HostTensorFloatView pinnedView{};
    bool error = false;
    std::string errorMsg;
};

void onHostResults(void* userdata,
                   const nva2f::IBlendshapeExecutor::HostResults& results,
                   std::error_code errorCode) {
    auto& cap = *static_cast<Capture*>(userdata);
    if (errorCode) {
        cap.error = true;
        cap.errorMsg = errorCode.message();
        return;
    }
    const auto& w = results.weights;
    cap.frames.emplace_back(w.Data(), w.Data() + w.Size());
    cap.timestamps.push_back(results.timeStampCurrentFrame);
}

bool onDeviceResults(void* userdata,
                     const nva2f::IBlendshapeExecutor::DeviceResults& results) {
    auto& cap = *static_cast<Capture*>(userdata);
    if (results.weights.Size() == 0) return true;
    if (auto ec = nva2x::CopyDeviceToHost(cap.pinnedView, results.weights,
                                          results.cudaStream)) {
        cap.error = true;
        cap.errorMsg = ec.message();
        return false;
    }
    if (cudaStreamSynchronize(results.cudaStream) != cudaSuccess) {
        cap.error = true;
        cap.errorMsg = "cudaStreamSynchronize failed in device callback";
        return false;
    }
    const float* d = cap.pinnedView.Data();
    cap.frames.emplace_back(d, d + cap.pinnedView.Size());
    cap.timestamps.push_back(results.timeStampCurrentFrame);
    return true;
}

std::string argValue(int argc, char** argv, const std::string& key,
                     const std::string& dflt = "") {
    for (int i = 1; i + 1 < argc; ++i)
        if (key == argv[i]) return argv[i + 1];
    return dflt;
}
bool argFlag(int argc, char** argv, const std::string& key) {
    for (int i = 1; i < argc; ++i)
        if (key == argv[i]) return true;
    return false;
}

} // namespace

int main(int argc, char** argv) {
    const std::string bundlePath = argValue(argc, argv, "--bundle");
    const std::string audioPath = argValue(argc, argv, "--audio");
    const std::string namesPath = argValue(argc, argv, "--names");
    const std::string outPath = argValue(argc, argv, "--out");
    const std::size_t fpsNum =
        std::stoul(argValue(argc, argv, "--fps-num", "30"));
    const std::size_t fpsDen =
        std::stoul(argValue(argc, argv, "--fps-den", "1"));
    const bool gpuSolver = argFlag(argc, argv, "--gpu-solver");
    if (bundlePath.empty() || audioPath.empty() || namesPath.empty() ||
        outPath.empty())
        die("usage: a2f_blendshape_run --bundle <model.json> --audio "
            "<wav16k> --names <names.txt> --out <weights.json> "
            "[--fps-num N] [--fps-den D] [--gpu-solver]");

    std::vector<std::string> names = readNames(namesPath);
    const std::vector<float> audio = readWav16kMono(audioPath);
    std::cout << "audio: " << audio.size() << " samples ("
              << audio.size() / 16000.0 << " s)" << std::endl;

    auto bundle = toUnique(nva2f::ReadRegressionBlendshapeSolveExecutorBundle(
        1, bundlePath.c_str(),
        nva2f::IGeometryExecutor::ExecutionOption::SkinTongue, gpuSolver,
        fpsNum, fpsDen, nullptr, nullptr));
    if (!bundle) die("bundle creation failed: " + bundlePath);
    auto& executor = bundle->GetExecutor();
    const std::size_t weightCount = executor.GetWeightCount();
    std::cout << "weight count: " << weightCount
              << ", result type: "
              << (executor.GetResultType() ==
                          nva2f::IBlendshapeExecutor::ResultsType::HOST
                      ? "HOST"
                      : executor.GetResultType() ==
                                nva2f::IBlendshapeExecutor::ResultsType::
                                    DEVICE
                            ? "DEVICE"
                            : "UNKNOWN")
              << std::endl;

    // Align names with the weight vector (drop a leading "neutral").
    if (names.size() == weightCount + 1 && names.front() == "neutral")
        names.erase(names.begin());
    if (names.size() != weightCount)
        die("names count " + std::to_string(names.size()) +
            " != weight count " + std::to_string(weightCount));

    Capture cap;
    if (executor.GetResultType() ==
        nva2f::IBlendshapeExecutor::ResultsType::HOST) {
        check(executor.SetResultsCallback(&onHostResults, &cap),
              "SetResultsCallback(host)");
    } else if (executor.GetResultType() ==
               nva2f::IBlendshapeExecutor::ResultsType::DEVICE) {
        cap.pinned.reset(nva2x::CreateHostPinnedTensorFloat(weightCount));
        cap.pinnedView = *cap.pinned;
        check(executor.SetResultsCallback(&onDeviceResults, &cap),
              "SetResultsCallback(device)");
    } else {
        die("unknown executor result type");
    }

    // Default (zero) emotion, as in the SDK sample — no A2E.
    {
        auto& emo = bundle->GetEmotionAccumulator(0);
        std::vector<float> zero(emo.GetEmotionSize(), 0.0f);
        check(emo.Accumulate(
                  0, nva2x::HostTensorFloatConstView{zero.data(), zero.size()},
                  bundle->GetCudaStream().Data()),
              "emotion Accumulate");
        check(emo.Close(), "emotion Close");
    }

    // Feed all audio, then close.
    check(bundle->GetAudioAccumulator(0).Accumulate(
              nva2x::HostTensorFloatConstView{audio.data(), audio.size()},
              bundle->GetCudaStream().Data()),
          "audio Accumulate");
    check(bundle->GetAudioAccumulator(0).Close(), "audio Close");

    // Offline execution loop.
    for (int iter = 0; iter < 100000; ++iter) {
        const std::size_t ready = nva2x::GetNbReadyTracks(executor);
        if (ready == 0 && !cap.frames.empty()) break;
        check(executor.Execute(nullptr), "Execute");
        check(bundle->GetCudaStream().Synchronize(), "stream Synchronize");
        if (cap.error) die("results callback error: " + cap.errorMsg);
    }
    check(executor.Wait(0), "executor Wait");
    check(bundle->GetCudaStream().Synchronize(), "final Synchronize");
    if (cap.error) die("results callback error: " + cap.errorMsg);
    if (cap.frames.empty()) die("no frames captured");

    std::cout << "frames captured: " << cap.frames.size() << std::endl;
    if (cap.timestamps.size() >= 2)
        std::cout << "timestamp first/last: " << cap.timestamps.front()
                  << " / " << cap.timestamps.back() << " (sample indices)"
                  << std::endl;

    // Write frame-major JSON for the bridge importer.
    std::ofstream out(outPath);
    if (!out) die("cannot open output: " + outPath);
    char num[64];
    out << "{\n  \"fps\": " << (fpsNum / fpsDen)
        << ",\n  \"blendshapeNames\": [";
    for (std::size_t i = 0; i < names.size(); ++i) {
        if (i) out << ", ";
        out << '"' << names[i] << '"';
    }
    out << "],\n  \"weights\": [";
    for (std::size_t f = 0; f < cap.frames.size(); ++f) {
        if (f) out << ",\n    ";
        out << '[';
        for (std::size_t i = 0; i < cap.frames[f].size(); ++i) {
            if (i) out << ", ";
            std::snprintf(num, sizeof(num), "%.9g",
                          static_cast<double>(cap.frames[f][i]));
            out << num;
        }
        out << ']';
    }
    out << "]\n}\n";
    std::cout << "wrote " << outPath << std::endl;
    return 0;
}
