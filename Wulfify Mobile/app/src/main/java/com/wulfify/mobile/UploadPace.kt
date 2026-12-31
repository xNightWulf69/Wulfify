package com.wulfify.mobile

// How fast covers may go to ImgBB. It has an upload limit but doesn't say what it is, so: covers for songs
// further ahead go slowly and only so many an hour, and once ImgBB says "Rate limit reached" nothing is sent
// for half an hour (longer each time in a row), because trying again keeps the limit going.
class UploadPace(private val now: () -> Long = System::currentTimeMillis) {
    private val sent = ArrayDeque<Long>()
    @Volatile private var until = 0L
    private var strikes = 0

    fun stopped() = now() < until
    fun minutesLeft() = ((until - now()) / 60_000 + 1).coerceAtLeast(1)

    // `place`: 0 is the next song. The next two don't wait their turn.
    @Synchronized fun mayAhead(place: Int): Boolean {
        val t = now()
        while (sent.isNotEmpty() && t - sent.first() >= HOUR) sent.removeFirst()
        if (stopped()) return false
        return place < 2 || (sent.size < PER_HOUR && (sent.isEmpty() || t - sent.last() >= GAP))
    }

    @Synchronized fun started() { sent.addLast(now()) }

    @Synchronized fun limited() {
        if (stopped()) return
        strikes++
        until = now() + minOf(HALF_HOUR shl (strikes - 1).coerceAtMost(3), 4 * HOUR)
    }

    @Synchronized fun worked() { strikes = 0 }

    companion object {
        const val AHEAD = 10
        private const val HOUR = 3_600_000L
        private const val HALF_HOUR = 1_800_000L
        private const val GAP = 20_000L
        private const val PER_HOUR = 40
    }
}
