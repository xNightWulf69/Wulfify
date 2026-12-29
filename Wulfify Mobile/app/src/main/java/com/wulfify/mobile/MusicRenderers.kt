package com.wulfify.mobile

import android.content.Context
import androidx.annotation.OptIn
import androidx.media3.common.audio.AudioProcessor
import androidx.media3.common.audio.SonicAudioProcessor
import androidx.media3.common.util.UnstableApi
import androidx.media3.exoplayer.DefaultRenderersFactory
import androidx.media3.exoplayer.audio.AudioSink
import androidx.media3.exoplayer.audio.DefaultAudioSink
import androidx.media3.exoplayer.audio.SilenceSkippingAudioProcessor

// The player's sound output, with a "Skip silence" that suits music.
//
// The one ExoPlayer comes with is made for speech: everything under 3 % volume counts as silence, and a tenth
// of a second of it is enough to cut. In a song that hits every slow fade-in and fade-out: small pieces were
// taken out all the way through, so the quiet start and end of songs sounded sped up and uneven (a fade-in of
// 8 seconds took 5.6). Here only what can't be heard goes: under 0.1 % (-60 dB), for half a second or more.
@OptIn(UnstableApi::class)
class MusicRenderers(context: Context) : DefaultRenderersFactory(context) {
    override fun buildAudioSink(context: Context, enableFloatOutput: Boolean, enableAudioTrackPlaybackParams: Boolean): AudioSink =
        DefaultAudioSink.Builder(context)
            .setEnableFloatOutput(enableFloatOutput)
            .setEnableAudioTrackPlaybackParams(enableAudioTrackPlaybackParams)
            // A player each: crossfade has two of them playing at once.
            .setAudioProcessorChain(DefaultAudioSink.DefaultAudioProcessorChain(emptyArray<AudioProcessor>(), silence(), SonicAudioProcessor()))
            .build()

    companion object {
        fun silence() = SilenceSkippingAudioProcessor(
            /* minimumSilenceDurationUs = */ 500_000L,
            /* silenceRetentionRatio = */ 0.1f,
            /* maxSilenceToKeepDurationUs = */ 500_000L,
            /* minVolumeToKeepPercentageWhenMuting = */ 10,
            /* silenceThresholdLevel = */ 33,
        )
    }
}
