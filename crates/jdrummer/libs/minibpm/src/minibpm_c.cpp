#include "minibpm_c.h"
#include "MiniBpm.h"

#include <cstddef>
#include <vector>

struct MiniBpmHandle {
    breakfastquay::MiniBPM bpm;
    std::vector<double> candidates;
    explicit MiniBpmHandle(float sample_rate) : bpm(sample_rate) {}
};

extern "C" MiniBpmHandle *minibpm_new(float sample_rate) {
    return new MiniBpmHandle(sample_rate);
}

extern "C" void minibpm_free(MiniBpmHandle *handle) {
    delete handle;
}

extern "C" void minibpm_set_range(MiniBpmHandle *handle, double min_bpm, double max_bpm) {
    if (handle) {
        handle->bpm.setBPMRange(min_bpm, max_bpm);
    }
}

extern "C" double minibpm_estimate(MiniBpmHandle *handle, const float *samples, int nsamples) {
    if (!handle || !samples || nsamples <= 0) {
        return 0.0;
    }
    handle->bpm.reset();
    double bpm = handle->bpm.estimateTempoOfSamples(samples, nsamples);
    handle->candidates = handle->bpm.getTempoCandidates();
    return bpm;
}

extern "C" int minibpm_candidates(MiniBpmHandle *handle, double *out, int max_out) {
    if (!handle || !out || max_out <= 0) {
        return 0;
    }
    int n = static_cast<int>(handle->candidates.size());
    if (n > max_out) {
        n = max_out;
    }
    for (int i = 0; i < n; ++i) {
        out[i] = handle->candidates[static_cast<size_t>(i)];
    }
    return n;
}
