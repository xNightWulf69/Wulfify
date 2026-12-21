package com.wulfify.mobile

import android.content.Context
import androidx.annotation.OptIn
import androidx.media3.common.MediaItem
import androidx.media3.common.util.UnstableApi
import androidx.media3.database.StandaloneDatabaseProvider
import androidx.media3.datasource.DefaultDataSource
import androidx.media3.datasource.DefaultHttpDataSource
import androidx.media3.datasource.cache.CacheDataSource
import androidx.media3.datasource.cache.LeastRecentlyUsedCacheEvictor
import androidx.media3.datasource.cache.SimpleCache
import androidx.media3.exoplayer.source.MediaSource
import androidx.media3.exoplayer.source.ProgressiveMediaSource
import java.io.File

// Keeps the most recently played songs on disk (up to 256 MB, oldest removed first), so replaying or
// skipping back is instant and uses no data. Downloaded songs are played straight from their own file.
@OptIn(UnstableApi::class)
object AudioCache {
    private const val MAX_BYTES = 256L * 1024 * 1024
    private var cache: SimpleCache? = null
    private var cacheFactory: CacheDataSource.Factory? = null
    private var plainFactory: DefaultDataSource.Factory? = null

    fun init(ctx: Context) {
        if (cache != null) return
        runCatching {
            val c = SimpleCache(File(ctx.cacheDir, "audio"), LeastRecentlyUsedCacheEvictor(MAX_BYTES), StandaloneDatabaseProvider(ctx))
            val http = DefaultHttpDataSource.Factory().setAllowCrossProtocolRedirects(true).setConnectTimeoutMs(15000).setReadTimeoutMs(20000)
            cache = c
            cacheFactory = CacheDataSource.Factory().setCache(c).setUpstreamDataSourceFactory(DefaultDataSource.Factory(ctx, http))
                .setFlags(CacheDataSource.FLAG_IGNORE_CACHE_ON_ERROR)
        }
        plainFactory = DefaultDataSource.Factory(ctx)
    }

    // The cache key is the song, not the address, because the address carries a login token that changes.
    fun source(item: MediaItem, key: String, remote: Boolean): MediaSource? {
        val f = (if (remote) cacheFactory else null) ?: plainFactory ?: return null
        val it2 = if (remote) item.buildUpon().setCustomCacheKey(key).build() else item
        return ProgressiveMediaSource.Factory(f).createMediaSource(it2)
    }

    fun size(): Long = cache?.cacheSpace ?: 0L
}
