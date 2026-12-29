package com.wulfify.mobile

import android.app.PendingIntent
import android.appwidget.AppWidgetManager
import android.appwidget.AppWidgetProvider
import android.content.ComponentName
import android.content.Context
import android.content.Intent
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Paint
import android.graphics.PorterDuff
import android.graphics.PorterDuffXfermode
import android.graphics.Rect
import android.graphics.RectF
import android.os.Bundle
import android.os.PowerManager
import android.os.SystemClock
import android.view.View
import android.widget.RemoteViews
import androidx.compose.runtime.snapshotFlow
import androidx.core.graphics.drawable.toBitmap
import coil.imageLoader
import coil.request.ImageRequest
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.Job
import kotlinx.coroutines.flow.distinctUntilChanged
import kotlinx.coroutines.launch
import kotlin.math.abs

// The home screen music widget. Placed at 5x2 it is the full design (cover, song, progress bar with
// tap-to-seek, times, shuffle / previous / play / next / repeat). It can be resized down to 2x1:
//   2 rows: narrower widths drop shuffle and repeat, the narrowest also the cover.
//   1 row:  cover, song and play; previous and next when there is room; the narrowest keeps cover + play.
// It reads Wulfify's own player, so it works offline and with no server. When nothing has played since
// the phone started, it shows the last song, paused, and Play carries on from there.
class PlayerWidgetProvider : AppWidgetProvider() {

    override fun onUpdate(context: Context, mgr: AppWidgetManager, ids: IntArray) {
        PlayerWidget.refresh(context, force = true)
    }

    override fun onAppWidgetOptionsChanged(context: Context, mgr: AppWidgetManager, id: Int, options: Bundle) {
        PlayerWidget.refresh(context, force = true)
    }

    override fun onReceive(context: Context, intent: Intent) {
        super.onReceive(context, intent)
        when (intent.action) {
            PlayerWidget.ACTION_PLAY -> if (Engine.isPlaying) Engine.playPause(false) else Engine.resumeOrStart()
            PlayerWidget.ACTION_NEXT -> if (Engine.current == null) Engine.resumeOrStart() else Engine.next()
            PlayerWidget.ACTION_PREV -> if (Engine.current == null) Engine.resumeOrStart() else Engine.prev()
            PlayerWidget.ACTION_SHUFFLE -> Engine.changeShuffle(!Engine.shuffle)
            PlayerWidget.ACTION_REPEAT -> Engine.setRepeatMode((Engine.repeatMode + 1) % 3)
            PlayerWidget.ACTION_SEEK -> {
                val step = intent.getIntExtra(PlayerWidget.EXTRA_STEP, -1)
                val d = Engine.duration
                if (Engine.current != null && d > 0 && step >= 0) Engine.seekTo(d * (step + 0.5) / PlayerWidget.SEEK_STEPS)
            }
            else -> return
        }
        PlayerWidget.refresh(context, force = false)
    }
}

object PlayerWidget {
    const val ACTION_PLAY = "com.wulfify.mobile.widget.PLAY"
    const val ACTION_NEXT = "com.wulfify.mobile.widget.NEXT"
    const val ACTION_PREV = "com.wulfify.mobile.widget.PREV"
    const val ACTION_SHUFFLE = "com.wulfify.mobile.widget.SHUFFLE"
    const val ACTION_REPEAT = "com.wulfify.mobile.widget.REPEAT"
    const val ACTION_SEEK = "com.wulfify.mobile.widget.SEEK"
    const val EXTRA_STEP = "step"
    const val SEEK_STEPS = 40

    private const val FLAGS = PendingIntent.FLAG_UPDATE_CURRENT or PendingIntent.FLAG_IMMUTABLE
    private const val CHRONO_DRIFT_MS = 1500L

    // Layout variants, chosen per widget from its size.
    private enum class Variant(val row: Boolean, val art: Boolean, val sides: Boolean, val extras: Boolean) {
        FULL(false, true, true, true),        // 5x2: exactly the original design
        MEDIUM(false, true, true, false),     // 3-4 wide, 2 high: no shuffle / repeat
        SMALL(false, false, true, false),     // 2 wide, 2 high: no cover either
        ROW_WIDE(true, true, true, false),    // 4-5 wide, 1 high: cover, song, previous / play / next
        ROW(true, true, false, false),        // 3 wide, 1 high: cover, song, play
        ROW_TINY(true, true, false, false),   // 2 wide, 1 high: cover and play
    }

    private class Snap(
        val key: String?, val title: String, val artist: String, val album: String,
        val durMs: Long, val posMs: Long, val playing: Boolean, val shuffle: Boolean, val repeat: Int,
        val live: Boolean,
    ) {
        val ticking: Boolean get() = playing && (durMs <= 0L || posMs < durMs)
        val progress: Int get() = if (durMs <= 0L) 0 else ((posMs * 1000L) / durMs).toInt().coerceIn(0, 1000)
    }

    private var started = false
    private var ids = IntArray(0)
    private val variants = HashMap<Int, Variant>()
    private var lastProgress = -1
    private var lastChronoBase = 0L
    private var lastTick = 0L
    // What the widgets show right now, to notice when that is no longer what is playing.
    private var drawn: List<Any?> = emptyList()
    private var drawnAt = 0L

    // Cover for the song shown: rounded once, then reused.
    private var artKey: String? = null
    private var art: Bitmap? = null
    private var artJob: Job? = null

    // Starts following the player (called once from the app).
    fun start(ctx: Context) {
        if (started) return
        started = true
        val app = ctx.applicationContext
        watchScreen(app)
        Store.scope.launch {
            snapshotFlow {
                listOf(Engine.current?.key, Engine.isPlaying, Engine.shuffle, Engine.repeatMode, Engine.duration.toLong(), PlaybackService.running)
            }.distinctUntilChanged().collect { refresh(app, force = false) }
        }
    }

    private fun signature(s: Snap): List<Any?> =
        listOf(s.key, s.title, s.playing, s.ticking, s.shuffle, s.repeat, s.durMs / 1000L, s.live, artKey == s.key && art != null)

    // Draws the widgets again when the screen comes on or the phone is unlocked, so what is there when the
    // home screen appears is always the song that is playing now.
    private fun watchScreen(app: Context) {
        val r = object : android.content.BroadcastReceiver() {
            override fun onReceive(c: Context, i: Intent) { refresh(app, force = true) }
        }
        val f = android.content.IntentFilter().apply {
            addAction(Intent.ACTION_SCREEN_ON)
            addAction(Intent.ACTION_USER_PRESENT)
        }
        runCatching {
            if (android.os.Build.VERSION.SDK_INT >= 33) app.registerReceiver(r, f, Context.RECEIVER_NOT_EXPORTED)
            else app.registerReceiver(r, f)
        }
    }

    private fun refreshIds(ctx: Context) {
        ids = AppWidgetManager.getInstance(ctx).getAppWidgetIds(ComponentName(ctx, PlayerWidgetProvider::class.java))
    }

    private fun variantFor(mgr: AppWidgetManager, id: Int): Variant {
        val o = mgr.getAppWidgetOptions(id)
        // Portrait width is the minimum width, portrait height the maximum height.
        val w = o.getInt(AppWidgetManager.OPTION_APPWIDGET_MIN_WIDTH, 320)
        val h = o.getInt(AppWidgetManager.OPTION_APPWIDGET_MAX_HEIGHT, 110)
        return if (h < 100) {
            when { w >= 250 -> Variant.ROW_WIDE; w >= 170 -> Variant.ROW; else -> Variant.ROW_TINY }
        } else {
            when { w >= 290 -> Variant.FULL; w >= 190 -> Variant.MEDIUM; else -> Variant.SMALL }
        }
    }

    private fun snap(): Snap {
        val t = Engine.current
        if (t != null) {
            val dur = (if (Engine.duration > 0) Engine.duration else t.dur) * 1000.0
            return Snap(t.key, t.title.uppercase(), t.artist, t.album, dur.toLong(), (Engine.posShown * 1000).toLong(),
                Engine.isPlaying, Engine.shuffle, Engine.repeatMode, true)
        }
        // Nothing loaded yet: the last song, paused where it was left.
        val p = Store.app.getSharedPreferences("wulfify_resume", 0)
        val last = p.getString("key", null)?.let { Engine.lookup(it) }
        if (last != null) {
            val pos = ((p.getString("pos", "0")?.toDoubleOrNull() ?: 0.0) * 1000).toLong()
            return Snap(last.key, last.title.uppercase(), last.artist, last.album, (last.dur * 1000).toLong(), pos,
                false, Engine.shuffle, Engine.repeatMode, false)
        }
        return Snap(null, "NOTHING PLAYING", "Start playing on Wulfify", "", 0L, 0L, false, Engine.shuffle, Engine.repeatMode, false)
    }

    // Redraws every music widget. force: also after a resize or when a widget was added.
    fun refresh(ctx: Context, force: Boolean) {
        val app = ctx.applicationContext
        refreshIds(app)
        if (ids.isEmpty()) return
        val s = snap()
        ensureArt(app, s)
        val mgr = AppWidgetManager.getInstance(app)
        // The buttons always open Wulfify's invisible widget page: Android always lets a widget button open
        // a page, which may then start playback and the playback service. Sending them straight to the
        // player only worked while the app was running; after Android closed it, the buttons still went
        // that way and playback started without a screen (which also crashed the Discord status).
        val direct = false
        for (id in ids) {
            val v = variantFor(mgr, id)
            variants[id] = v
            try {
                mgr.updateAppWidget(id, build(app, v, s, direct))
            } catch (e: Exception) {
                // a launcher refusing an update: the next change tries again
            }
        }
        lastProgress = s.progress
        lastChronoBase = SystemClock.elapsedRealtime() - s.posMs
        drawn = signature(s)
        drawnAt = SystemClock.elapsedRealtime()
    }

    // Called by the player's clock: moves the progress bar (once a second at most, only while the screen
    // is on) and corrects the elapsed time after a seek.
    fun tick(ctx: Context) {
        if (ids.isEmpty()) return
        val now = SystemClock.elapsedRealtime()
        if (now - lastTick < 1000L) return
        lastTick = now
        val app = ctx.applicationContext
        val pm = app.getSystemService(Context.POWER_SERVICE) as? PowerManager
        if (pm != null && !pm.isInteractive) return
        val s = snap()
        // Something changed without the widget being told, or it has been a while: draw all of it again.
        // (A small update that a launcher misses while its home screen is hidden is lost; this puts it right.)
        if (signature(s) != drawn || (s.playing && now - drawnAt > 60_000L)) { refresh(app, force = false); return }
        val base = now - s.posMs
        val jumped = abs(base - lastChronoBase) > CHRONO_DRIFT_MS && (s.playing || abs(base - lastChronoBase) > CHRONO_DRIFT_MS * 2)
        if (s.progress == lastProgress && !jumped) return
        val mgr = AppWidgetManager.getInstance(app)
        val full = ids.filter { variants[it]?.row == false }.toIntArray()
        if (full.isEmpty()) return
        try {
            val rv = RemoteViews(app.packageName, R.layout.widget_player)
            rv.setProgressBar(R.id.progress, 1000, s.progress, false)
            if (jumped) {
                rv.setChronometer(R.id.elapsed, base, null, s.ticking)
                lastChronoBase = base
            }
            mgr.partiallyUpdateAppWidget(full, rv)
            lastProgress = s.progress
        } catch (e: Exception) {
            // ignore: the next full draw sends everything
        }
    }

    private fun build(ctx: Context, v: Variant, s: Snap, direct: Boolean): RemoteViews {
        val rv = RemoteViews(ctx.packageName, if (v.row) R.layout.widget_player_row else R.layout.widget_player)

        // Colours and transparency from Settings > Widget.
        val st = WidgetStyle
        rv.setInt(R.id.bg_fill, "setColorFilter", st.bgColor())
        setAlpha(rv, R.id.bg_fill, st.fillAlpha())
        rv.setInt(R.id.bg_border, "setColorFilter", st.borderColor())
        setAlpha(rv, R.id.bg_border, st.borderAlpha())
        rv.setInt(R.id.play_bg, "setColorFilter", st.playColor())
        setAlpha(rv, R.id.play_bg, WidgetStyle.PLAY_ALPHA)
        val buttons = st.buttonColor()
        rv.setInt(R.id.play_icon, "setColorFilter", buttons)
        rv.setInt(R.id.btn_prev, "setColorFilter", buttons)
        rv.setInt(R.id.btn_next, "setColorFilter", buttons)
        rv.setTextColor(R.id.title, st.textMain())
        rv.setTextColor(R.id.artist, st.textSoft())

        rv.setTextViewText(R.id.title, s.title)
        rv.setTextViewText(R.id.artist, s.artist)

        val a = art
        if (s.key != null && a != null && artKey == s.key) rv.setImageViewBitmap(R.id.art, a)
        else rv.setImageViewResource(R.id.art, R.drawable.w_art_placeholder)
        rv.setViewVisibility(R.id.art, if (v.art) View.VISIBLE else View.GONE)

        rv.setImageViewResource(R.id.play_icon, if (s.playing) R.drawable.w_ic_pause else R.drawable.w_ic_play)
        // "toggle" and not "play": the page looks at what the player is doing when the button is tapped.
        rv.setOnClickPendingIntent(R.id.btn_play, button(ctx, ACTION_PLAY, "toggle", 1, direct))
        rv.setOnClickPendingIntent(R.id.btn_next, button(ctx, ACTION_NEXT, "next", 2, direct))
        rv.setOnClickPendingIntent(R.id.btn_prev, button(ctx, ACTION_PREV, "prev", 3, direct))
        rv.setViewVisibility(R.id.btn_prev, if (v.sides) View.VISIBLE else View.GONE)
        rv.setViewVisibility(R.id.btn_next, if (v.sides) View.VISIBLE else View.GONE)

        // Tapping anything that isn't a button opens Wulfify.
        ctx.packageManager.getLaunchIntentForPackage(ctx.packageName)?.let {
            rv.setOnClickPendingIntent(R.id.root, PendingIntent.getActivity(ctx, 100, it, FLAGS))
        }

        if (v.row) {
            rv.setViewVisibility(R.id.text_block, if (v == Variant.ROW_TINY) View.GONE else View.VISIBLE)
            return rv
        }

        rv.setTextColor(R.id.album, st.textFaint())
        rv.setTextColor(R.id.elapsed, st.textSoft())
        rv.setTextColor(R.id.duration, st.textSoft())
        // Progress bar: the blue gradient by default; the accent colour when one is set (Android 12+).
        if (canTintProgress) {
            val accent = st.accent()
            rv.setColorStateList(R.id.progress, "setProgressTintList",
                if (accent != null) android.content.res.ColorStateList.valueOf(0xFF000000.toInt() or accent) else null)
        }
        rv.setTextViewText(R.id.album, s.album)
        rv.setViewVisibility(R.id.album, if (s.album.isBlank()) View.GONE else View.VISIBLE)
        rv.setTextViewText(R.id.duration, formatTime(s.durMs))
        rv.setProgressBar(R.id.progress, 1000, s.progress, false)
        rv.setChronometer(R.id.elapsed, SystemClock.elapsedRealtime() - s.posMs, null, s.ticking)
        for (i in 0 until SEEK_STEPS) rv.setOnClickPendingIntent(seekId(ctx, i), seek(ctx, i))

        rv.setImageViewResource(R.id.btn_shuffle, R.drawable.w_ic_shuffle)
        rv.setInt(R.id.btn_shuffle, "setColorFilter", if (s.shuffle) st.activeColor() else buttons)
        rv.setImageViewResource(R.id.btn_repeat, if (s.repeat == 2) R.drawable.w_ic_repeat_one else R.drawable.w_ic_repeat)
        rv.setInt(R.id.btn_repeat, "setColorFilter", if (s.repeat != 0) st.activeColor() else buttons)
        rv.setOnClickPendingIntent(R.id.btn_shuffle, button(ctx, ACTION_SHUFFLE, "shuffle", 4, direct))
        rv.setOnClickPendingIntent(R.id.btn_repeat, button(ctx, ACTION_REPEAT, "repeat", 5, direct))
        rv.setViewVisibility(R.id.btn_shuffle, if (v.extras) View.VISIBLE else View.GONE)
        rv.setViewVisibility(R.id.btn_repeat, if (v.extras) View.VISIBLE else View.GONE)
        return rv
    }

    // A widget may only call view methods Android marks as remotable; calling another one makes the whole
    // widget fail to load, so the optional ones are checked first (the same way Android checks them).
    private fun remotable(cls: Class<*>, name: String, param: Class<*>): Boolean = try {
        cls.getMethod(name, param).annotations.any { it.annotationClass.java.simpleName == "RemotableViewMethod" }
    } catch (e: Exception) {
        false
    }
    private val canImageAlpha by lazy { remotable(android.widget.ImageView::class.java, "setImageAlpha", Integer.TYPE) }
    private val canViewAlpha by lazy { remotable(android.widget.ImageView::class.java, "setAlpha", java.lang.Float.TYPE) }
    private val canTintProgress by lazy {
        android.os.Build.VERSION.SDK_INT >= 31 &&
            remotable(android.widget.ProgressBar::class.java, "setProgressTintList", android.content.res.ColorStateList::class.java)
    }

    private fun setAlpha(rv: RemoteViews, id: Int, alpha255: Int) {
        if (canImageAlpha) rv.setInt(id, "setImageAlpha", alpha255)
        else if (canViewAlpha) rv.setFloat(id, "setAlpha", alpha255 / 255f)
    }

    private fun button(ctx: Context, action: String, page: String, code: Int, direct: Boolean): PendingIntent {
        if (direct) {
            val i = Intent(ctx, PlayerWidgetProvider::class.java).setAction(action)
            return PendingIntent.getBroadcast(ctx, code, i, FLAGS)
        }
        val i = Intent(ctx, WidgetActionActivity::class.java)
            .putExtra(WidgetActionActivity.EXTRA_ACTION, page)
            .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_NO_ANIMATION)
        return PendingIntent.getActivity(ctx, 50 + code, i, FLAGS)
    }

    private fun seek(ctx: Context, step: Int): PendingIntent {
        val i = Intent(ctx, PlayerWidgetProvider::class.java).setAction(ACTION_SEEK).putExtra(EXTRA_STEP, step)
        return PendingIntent.getBroadcast(ctx, 200 + step, i, FLAGS)
    }

    private var seekIds: IntArray? = null
    private fun seekId(ctx: Context, i: Int): Int {
        var s = seekIds
        if (s == null) {
            s = IntArray(SEEK_STEPS) { n -> ctx.resources.getIdentifier("seek_$n", "id", ctx.packageName) }
            seekIds = s
        }
        return s[i]
    }

    // Loads and rounds the song's cover in the background (saved covers work offline), then redraws.
    private fun ensureArt(ctx: Context, s: Snap) {
        val key = s.key
        if (key == null) { artKey = null; art = null; return }
        if (key == artKey) return
        val t = Engine.lookup(key) ?: return
        val model = Media.cover(t, 500) ?: run { artKey = key; art = null; return }
        artJob?.cancel()
        artJob = Store.scope.launch {
            val bmp = kotlin.runCatching {
                val req = ImageRequest.Builder(ctx).data(model).size(320).allowHardware(false).build()
                ctx.imageLoader.execute(req).drawable?.toBitmap()
            }.getOrNull()
            val rounded = if (bmp != null) kotlinx.coroutines.withContext(Dispatchers.Default) { rounded(bmp, 320, 64f) } else null
            // Another song came along while this cover was loading.
            if (snap().key != key) return@launch
            artKey = key
            art = rounded
            refresh(ctx, force = false)
        }
    }

    // Centre-crops to a square and rounds the corners (same as the original widget).
    private fun rounded(src: Bitmap, size: Int, radius: Float): Bitmap {
        val out = Bitmap.createBitmap(size, size, Bitmap.Config.ARGB_8888)
        val c = Canvas(out)
        val p = Paint(Paint.ANTI_ALIAS_FLAG)
        c.drawRoundRect(RectF(0f, 0f, size.toFloat(), size.toFloat()), radius, radius, p)
        p.xfermode = PorterDuffXfermode(PorterDuff.Mode.SRC_IN)
        val side = minOf(src.width, src.height)
        val sx = (src.width - side) / 2
        val sy = (src.height - side) / 2
        c.drawBitmap(src, Rect(sx, sy, sx + side, sy + side), Rect(0, 0, size, size), p)
        return out
    }

    private fun formatTime(ms: Long): String {
        val total = (ms / 1000L).toInt()
        return "${total / 60}:${(total % 60).toString().padStart(2, '0')}"
    }
}
