#include <algorithm>
#include <array>
#include <cmath>
#include <csignal>
#include <cstdio>
#include <cstdint>
#include <filesystem>
#include <fstream>
#include <iostream>
#include <limits>
#include <memory>
#include <stdexcept>
#include <string>
#include <unordered_map>
#include <vector>

#include <fftw3.h>
#include <nlohmann/json.hpp>
#include <onnxruntime_cxx_api.h>
#include <unistd.h>

namespace fs = std::filesystem;
using Json = nlohmann::json;

constexpr int sampleRate = 48000;
constexpr int windowSize = 2400;
constexpr int hop = 600;
constexpr int bins = windowSize / 2 + 1;
static_assert(__BYTE_ORDER__ == __ORDER_LITTLE_ENDIAN__, "PCM output requires little-endian samples");

class Inference {
public:
    explicit Inference(int threads) {
        options.SetIntraOpNumThreads(threads);
        options.SetInterOpNumThreads(1);
        options.SetExecutionMode(ORT_SEQUENTIAL);
        options.SetGraphOptimizationLevel(ORT_ENABLE_BASIC);
        options.DisableCpuMemArena();
        options.DisableMemPattern();
        options.AddConfigEntry("session.disable_prepacking", "1");
        options.AddConfigEntry("session.intra_op.allow_spinning", "0");
    }

    Ort::Session open(const fs::path& path) { return Ort::Session(env, path.c_str(), options); }

    template <class T, size_t N>
    Ort::Value tensor(T* data, size_t size, const std::array<int64_t, N>& shape) {
        return Ort::Value::CreateTensor<T>(memory, data, size, shape.data(), N);
    }

    static std::vector<Ort::Value> run(Ort::Session& session,
                                       std::initializer_list<const char*> inputs,
                                       const Ort::Value* values,
                                       std::initializer_list<const char*> outputs) {
        return session.Run(Ort::RunOptions{nullptr}, inputs.begin(), values, inputs.size(),
                           outputs.begin(), outputs.size());
    }

private:
    Ort::Env env{ORT_LOGGING_LEVEL_WARNING, "ruvoice"};
    Ort::SessionOptions options;
    Ort::MemoryInfo memory = Ort::MemoryInfo::CreateCpu(OrtDeviceAllocator, OrtMemTypeDefault);
};

static Json matrix(const Ort::Value& tensor, size_t rows, size_t width) {
    const auto* values = tensor.GetTensorData<float>();
    Json result = Json::array();
    for (size_t i = 0; i < rows; ++i) {
        result.push_back(std::vector<float>(values + i * width, values + (i + 1) * width));
    }
    return result;
}

class StressInference {
public:
    StressInference(const fs::path& models, int threads) : inference(threads), models(models) {}

    Json accentor(const Json& request) {
        if (!accentSession) {
            accentSession = inference.open(models / "accentor.onnx");
            std::ifstream file(models / "ngrams.tsv");
            for (std::string line; std::getline(file, line);) {
                const size_t tab = line.find('\t');
                auto gram = line.substr(tab + 1);
                maxGram = std::max(maxGram, gram.size());
                grams.emplace(std::move(gram), std::stoll(line.substr(0, tab)));
            }
            unknown = grams.at("UNK");
        }
        auto words = request.at("words").get<std::vector<std::string>>();
        size_t width = 0;
        std::vector<std::vector<int64_t>> rows;
        for (const auto& word : words) {
            const auto padded = "<" + word + ">";
            std::vector<int64_t> row;
            for (size_t length = 1; length <= std::min(padded.size(), maxGram); ++length) {
                for (size_t start = 0; start + length <= padded.size(); ++start) {
                    const auto it = grams.find(padded.substr(start, length));
                    if (it != grams.end()) row.push_back(it->second);
                }
            }
            if (row.empty()) row.push_back(unknown);
            width = std::max(width, row.size());
            rows.push_back(std::move(row));
        }
        std::vector<int64_t> ids(rows.size() * width);
        std::vector<float> mask(ids.size());
        for (size_t i = 0; i < rows.size(); ++i) {
            std::copy(rows[i].begin(), rows[i].end(), ids.begin() + i * width);
            std::fill_n(mask.begin() + i * width, rows[i].size(), 1.f);
        }
        const std::array shape{int64_t(rows.size()), int64_t(width)};
        const std::array input{inference.tensor(ids.data(), ids.size(), shape),
                               inference.tensor(mask.data(), mask.size(), shape)};
        auto result = Inference::run(accentSession, {"indices", "mask"}, input.data(), {"stress", "yo"});
        return Json::array({matrix(result[0], rows.size(), 10), matrix(result[1], rows.size(), 7)});
    }

    Json homo(const Json& request) {
        if (!homoSession) homoSession = inference.open(models / "homo.onnx");
        const auto rows = request.at("ids").get<std::vector<std::vector<int64_t>>>();
        auto starts = request.at("starts").get<std::vector<int64_t>>();
        auto ends = request.at("ends").get<std::vector<int64_t>>();
        std::vector<float> output;
        for (size_t i = 0; i < rows.size(); ++i) {
            auto ids = rows[i];
            const std::array rowShape{int64_t(1), int64_t(ids.size())};
            const std::array one{int64_t(1)};
            const std::array inputs{inference.tensor(ids.data(), ids.size(), rowShape),
                                    inference.tensor(&starts[i], 1, one),
                                    inference.tensor(&ends[i], 1, one)};
            auto result = Inference::run(homoSession, {"ids", "starts", "ends"}, inputs.data(), {"logits"});
            output.push_back(result[0].GetTensorData<float>()[0]);
        }
        return output;
    }

private:
    Inference inference;
    fs::path models;
    Ort::Session accentSession{nullptr};
    Ort::Session homoSession{nullptr};
    std::unordered_map<std::string, int64_t> grams;
    int64_t unknown = 0;
    size_t maxGram = 0;
};

enum class AudioFormat { Wave, Raw };

class AudioOutput {
public:
    AudioOutput(FILE* handle, AudioFormat format) : handle(handle), format(format) {
        if (format == AudioFormat::Raw) return;
        write("RIFF", 4);
        le32(0);
        write("WAVEfmt ", 8);
        le32(16);
        le16(1);
        le16(1);
        le32(sampleRate);
        le32(sampleRate * 2);
        le16(2);
        le16(16);
        write("data", 4);
        le32(0);
    }

    void silence(int ms) {
        if (ms < 0) throw std::runtime_error("Negative silence duration");
        auto remaining = uint64_t(ms) * sampleRate / 1000;
        const std::array<int16_t, 4096> zeros{};
        while (remaining > 0) {
            const size_t batch = std::min<uint64_t>(remaining, zeros.size());
            append(zeros.data(), batch);
            remaining -= batch;
        }
    }

    void audio(const std::vector<float>& signal, const std::vector<float>& envelope) {
        constexpr size_t trim = (windowSize - hop) / 2;
        constexpr size_t fade = sampleRate / 200;
        const size_t count = signal.size() - 2 * trim;
        std::array<int16_t, 4096> pcm;
        for (size_t offset = 0; offset < count;) {
            const size_t batch = std::min(count - offset, pcm.size());
            for (size_t i = 0; i < batch; ++i) {
                const size_t pos = offset + i;
                const size_t index = trim + pos;
                const float gain = float(std::min({pos, count - pos - 1, fade})) / fade;
                const float value = gain * signal[index] / envelope[index];
                if (!std::isfinite(value)) throw std::runtime_error("Non-finite synthesized audio");
                pcm[i] = int16_t(std::lrint(std::clamp(value, -0.97f, 0.97f) * 32767));
            }
            append(pcm.data(), batch);
            offset += batch;
        }
    }

    void finish() {
        if (format == AudioFormat::Wave) {
            if (std::fseek(handle, 4, SEEK_SET) != 0) fail();
            le32(36 + countBytes);
            if (std::fseek(handle, 40, SEEK_SET) != 0) fail();
            le32(countBytes);
        }
        if (std::fflush(handle) != 0) fail();
    }

private:
    FILE* handle;
    AudioFormat format;
    uint32_t countBytes = 0;

    [[noreturn]] void fail() const {
        throw std::runtime_error(format == AudioFormat::Wave ? "Could not write WAV" : "Could not write raw PCM");
    }
    void write(const void* data, size_t count) {
        if (std::fwrite(data, 1, count, handle) != count) fail();
    }
    void le16(uint16_t v) {
        const uint8_t bytes[] = {uint8_t(v), uint8_t(v >> 8)};
        write(bytes, sizeof(bytes));
    }
    void le32(uint32_t v) {
        le16(uint16_t(v));
        le16(uint16_t(v >> 16));
    }
    void append(const int16_t* data, size_t count) {
        const size_t bytes = 2 * count;
        if (format == AudioFormat::Wave) {
            if (bytes > std::numeric_limits<uint32_t>::max() - 36 - countBytes)
                throw std::runtime_error("WAV exceeds the 4 GiB container limit");
            countBytes += bytes;
        }
        write(data, bytes);
    }
};

class Vocoder {
public:
    explicit Vocoder(const fs::path& path) {
        std::ifstream file(path, std::ios::binary);
        if (!file.read(reinterpret_cast<char*>(window.data()), sizeof(window)))
            throw std::runtime_error("Could not read the Fourier window");
        inverse = fftwf_plan_dft_c2r_1d(windowSize, frequency, time.data(), FFTW_ESTIMATE);
        if (!inverse) throw std::runtime_error("Could not create the inverse FFT plan");
    }

    ~Vocoder() { fftwf_destroy_plan(inverse); }

    void audio(Inference& inference, Ort::Session& head, Ort::Value& hidden, AudioOutput& output) {
        const auto frames = hidden.GetTensorTypeAndShapeInfo().GetShape()[1];
        if (frames <= 0) throw std::runtime_error("Acoustic model returned no frames");
        const size_t length = size_t(frames - 1) * hop + windowSize;
        std::vector<float> signal(length), envelope(length);
        auto* data = hidden.GetTensorMutableData<float>();
        for (int64_t offset = 0; offset < frames; offset += 32) {
            const auto block = std::min<int64_t>(32, frames - offset);
            const std::array shape{int64_t(1), block, int64_t(512)};
            const auto tensor = inference.tensor(data + offset * 512, size_t(block) * 512, shape);
            auto spectrum = Inference::run(head, {"hidden"}, &tensor, {"spectrum"});
            const float* values = spectrum[0].GetTensorData<float>();
            for (int64_t i = 0; i < block; ++i) {
                const float* frame = values + i * 2 * bins;
                for (int j = 0; j < bins; ++j) {
                    const float mag = std::min(std::exp(frame[j]), 100.f);
                    frequency[j][0] = mag * std::cos(frame[bins + j]);
                    frequency[j][1] = mag * std::sin(frame[bins + j]);
                }
                fftwf_execute(inverse);
                const size_t begin = size_t(offset + i) * hop;
                for (int j = 0; j < windowSize; ++j) {
                    signal[begin + j] += time[j] * window[j] / windowSize;
                    envelope[begin + j] += window[j] * window[j];
                }
            }
        }
        output.audio(signal, envelope);
    }

private:
    std::array<float, windowSize> window, time;
    fftwf_complex frequency[bins];
    fftwf_plan inverse = nullptr;
};

static void synthesize(const fs::path& models, const fs::path& backbone, int threads, AudioOutput& output) {
    std::string line;
    if (!std::getline(std::cin, line)) throw std::runtime_error("Missing synthesis plan");
    const auto metadata = Json::parse(line);
    int64_t speaker = metadata.at("speaker");
    output.silence(metadata.at("lead_in"));
    Inference inference(threads);
    auto acoustic = inference.open(models / "acoustic.onnx");
    auto convnext = inference.open(backbone);
    auto head = inference.open(models / "head.onnx");
    Vocoder vocoder(models / "window.f32");
    while (std::getline(std::cin, line)) {
        const auto chunk = Json::parse(line);
        if (chunk.contains("seq")) {
            auto seq = chunk.at("seq").get<std::vector<int64_t>>();
            auto rates = chunk.at("rates").get<std::vector<float>>();
            auto pitches = chunk.at("pitches").get<std::vector<float>>();
            auto types = chunk.at("type_ids").get<std::vector<int64_t>>();
            auto focus = chunk.at("focus").get<std::vector<int64_t>>();
            auto overrides = chunk.at("overrides").get<std::vector<int64_t>>();
            const std::array shape{int64_t(1), int64_t(seq.size())};
            const std::array speakerShape{int64_t(1)};
            const std::array input{
                inference.tensor(seq.data(), seq.size(), shape),
                inference.tensor(&speaker, 1, speakerShape),
                inference.tensor(rates.data(), rates.size(), shape),
                inference.tensor(pitches.data(), pitches.size(), shape),
                inference.tensor(types.data(), types.size(), shape),
                inference.tensor(focus.data(), focus.size(), shape),
                inference.tensor(overrides.data(), overrides.size(), shape)
            };
            auto mel = Inference::run(acoustic, {"sequence", "speaker", "rates", "pitches", "types", "focus", "overrides"},
                                      input.data(), {"mel"});
            auto hidden = Inference::run(convnext, {"mel"}, mel.data(), {"hidden"});
            vocoder.audio(inference, head, hidden[0], output);
        }
        output.silence(chunk.at("pause"));
    }
    output.finish();
}

int main(int argc, char** argv) {
    try {
        if (argc == 4 && std::string(argv[1]) == "stress") {
            StressInference model(argv[2], std::stoi(argv[3]));
            for (std::string line; std::getline(std::cin, line);) {
                const auto request = Json::parse(line);
                const auto op = request.at("op");
                if (op == "accentor") std::cout << model.accentor(request).dump() << std::endl;
                else if (op == "homo") std::cout << model.homo(request).dump() << std::endl;
                else throw std::invalid_argument("Unknown stress operation");
            }
            return 0;
        }
        if (argc == 5 && std::string(argv[1]) == "synth-raw") {
            if (std::signal(SIGPIPE, SIG_IGN) == SIG_ERR)
                throw std::runtime_error("Could not configure raw PCM output");
            AudioOutput output(stdout, AudioFormat::Raw);
            synthesize(argv[2], argv[3], std::stoi(argv[4]), output);
            return 0;
        }
        if (argc == 6 && std::string(argv[1]) == "synth") {
            std::vector<char> temporary;
            const auto pattern = std::string(argv[5]) + ".tmp.XXXXXX";
            temporary.assign(pattern.begin(), pattern.end());
            temporary.push_back('\0');
            const int fd = mkstemp(temporary.data());
            if (fd < 0) throw std::runtime_error("Could not create output WAV");
            try {
                auto closeFile = [](FILE* handle) { std::fclose(handle); };
                std::unique_ptr<FILE, decltype(closeFile)> file(fdopen(fd, "wb"), closeFile);
                if (!file) {
                    close(fd);
                    throw std::runtime_error("Could not open output WAV");
                }
                AudioOutput output(file.get(), AudioFormat::Wave);
                synthesize(argv[2], argv[3], std::stoi(argv[4]), output);
                if (std::fclose(file.release()) != 0) throw std::runtime_error("Could not close output WAV");
                fs::rename(temporary.data(), argv[5]);
            } catch (...) {
                unlink(temporary.data());
                throw;
            }
            return 0;
        }
        throw std::invalid_argument("Invalid ruvoice-engine invocation");
    } catch (const std::exception& error) {
        std::cerr << "ruvoice-tts: " << error.what() << '\n';
        return 1;
    }
}
