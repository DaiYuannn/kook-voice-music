"""One instance per panel. Use on GUI thread only."""
class Display:
    def __init__(self, title_writer, artist_writer, progress_writer):
        self.writers = (title_writer, artist_writer, progress_writer)
        self.last = (None, None, None)

    def update(self, title, artist, position, duration):
        # Both time inputs are seconds. Progress widget range is 0..1000.
        seconds = max(0, int(position or 0))
        length = max(0, int(duration or 0))
        progress = min(1000, seconds * 1000 // length) if length else 0
        values = (str(title or '暂无播放'), str(artist or '—'), progress)
        if values == self.last:
            return
        for write, old, new in zip(self.writers, self.last, values):
            if old != new:
                write(new)
        self.last = values
