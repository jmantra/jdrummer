/* C ABI for MiniBPM, used by jdrummer's groove matcher. */
#pragma once

#ifdef __cplusplus
extern "C" {
#endif

typedef struct MiniBpmHandle MiniBpmHandle;

MiniBpmHandle *minibpm_new(float sample_rate);
void minibpm_free(MiniBpmHandle *handle);
void minibpm_set_range(MiniBpmHandle *handle, double min_bpm, double max_bpm);
double minibpm_estimate(MiniBpmHandle *handle, const float *samples, int nsamples);
int minibpm_candidates(MiniBpmHandle *handle, double *out, int max_out);

#ifdef __cplusplus
}
#endif
