package com.wulfify.mobile

import android.app.Application
import coil.ImageLoader
import coil.ImageLoaderFactory
import coil.disk.DiskCache
import coil.memory.MemoryCache

class WulfifyApp : Application(), ImageLoaderFactory {
    override fun onCreate() {
        super.onCreate()
        Store.init(this)
        Engine.init(this)
        Browse.init()
        Library.startBackgroundWork()
    }

    override fun newImageLoader(): ImageLoader = ImageLoader.Builder(this)
        .memoryCache { MemoryCache.Builder(this).maxSizePercent(0.15).build() }
        .diskCache { DiskCache.Builder().directory(cacheDir.resolve("covers")).maxSizeBytes(200L * 1024 * 1024).build() }
        // Use saved covers even when the server says they are old, so covers still show offline.
        .respectCacheHeaders(false)
        .crossfade(true)
        .build()
}
