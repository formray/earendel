// The browser's own player for a sample the host made (Voice › Listen).

/** Plays a WAV; `ended` when it finishes by itself. Returns the stop. */
export function playWav(wav: Blob, ended: () => void): () => void {
  const url = URL.createObjectURL(wav);
  const audio = new Audio(url);
  const done = () => URL.revokeObjectURL(url);
  audio.onended = () => {
    done();
    ended();
  };
  void audio.play().catch(() => {
    done();
    ended();
  });
  return () => {
    audio.onended = null;
    audio.pause();
    done();
  };
}
