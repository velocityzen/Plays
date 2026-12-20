// Plays: gamma (see PLAYS.md), which bends the encoded signal between black
// and SDR white, and beyond white alike. The same as Plays' apply_gamma.
float3 apply_gamma(float3 signal, float gamma) {
  if (gamma == 1.0) {
    return signal;
  }
  return sign(signal) * pow(abs(signal), 1.0 / gamma);
}
