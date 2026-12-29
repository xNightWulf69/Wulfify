package com.wulfify.mobile

import android.app.Application
import coil.ImageLoader
import coil.ImageLoaderFactory
import coil.disk.DiskCache
import coil.memory.MemoryCache

class WulfifyApp : Application(), ImageLoaderFactory {
    override fun onCreate() {
        super.onCreate()
        deliverStateChanges()
        Store.init(this)
        Engine.init(this)
        Browse.init()
        Library.startBackgroundWork()
    }

    // The widget and the notification buttons follow the player's state. Compose only passes changes of that
    // state on once an app screen has been opened, so after Android had closed Wulfify and music was started
    // from the widget (or a headset), the widget kept showing the old song. This passes them on from the start.
    private fun deliverStateChanges() {
        val h = android.os.Handler(android.os.Looper.getMainLooper())
        val waiting = java.util.concurrent.atomic.AtomicBoolean(false)
        androidx.compose.runtime.snapshots.Snapshot.registerGlobalWriteObserver {
            if (waiting.compareAndSet(false, true)) h.post {
                waiting.set(false)
                androidx.compose.runtime.snapshots.Snapshot.sendApplyNotifications()
            }
        }
    }

    override fun newImageLoader(): ImageLoader = ImageLoader.Builder(this)
        .memoryCache { MemoryCache.Builder(this).maxSizePercent(0.15).build() }
        .diskCache { DiskCache.Builder().directory(cacheDir.resolve("covers")).maxSizeBytes(200L * 1024 * 1024).build() }
        // Use saved covers even when the server says they are old, so covers still show offline.
        .respectCacheHeaders(false)
        .crossfade(true)
        .build()
}
