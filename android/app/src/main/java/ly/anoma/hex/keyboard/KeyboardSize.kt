package ly.anoma.hex.keyboard

import android.content.res.Resources

/** Settings › Keyboard › Height, named as Gboard named its heights before it replaced them with Resize. Each step
 * is the rows' step as a share of Normal's, the screen's own ([KeyRows]); the gaps between rows stay, so only the
 * keys grow or shrink, as Gboard's Resize does (Gboard 15.1, emulator: from 0.69 to 1.62 of the step, its gaps
 * always 12 dp). The strip, the keys' widths and the space under the bottom row never change. Saved by [key]. */
internal enum class KeyboardHeight(val key: String, val share: Float) {
    ExtraShort("extra_short", 0.75f),
    Short("short", 0.83f),
    MidShort("mid_short", 0.92f),
    Normal("normal", 1f),
    MidTall("mid_tall", 1.08f),
    Tall("tall", 1.17f),
    ExtraTall("extra_tall", 1.25f);

    /** [rows] at this height: the step scaled, the gap under the keys kept. */
    fun of(rows: RowSize): RowSize = scaled(rows, share)

    /** This step on Labs › Keyboard › Custom height's slider. */
    val percent: Int get() = Math.round(share * 100)

    companion object {
        fun of(key: String?) = entries.firstOrNull { it.key == key } ?: Normal

        /** [rows] with their step at [share] of the screen's, the gap under the keys kept. */
        fun scaled(rows: RowSize, share: Float): RowSize {
            val pitch = rows.pitch * share
            return RowSize(pitch, pitch - rows.gap)
        }
    }
}

/** Labs › Keyboard › Custom height (#4077): Settings › Keyboard › Height in steps of 1% instead of Gboard's old
 * named steps, from Extra short's 75% to Extra tall's 125% of Normal, for a height between two of them (Gboard 18.6
 * on a 384 dp Galaxy S23 Ultra measured 53 dp rows, 105% of Normal's 50.3). The rows change as at a named step:
 * the gaps between them stay. */
internal object CustomHeight {
    const val MIN = 75
    const val MAX = 125
    const val STEP = 1

    /** [percent] on the slider: kept inside its range. */
    fun clamp(percent: Int) = percent.coerceIn(MIN, MAX)
}

/** Labs › Keyboard › Hold delay: how long a key is held before its accents or symbols show, and the space bar before
 * its hold acts. Default is exactly today's: [KeyboardMetrics.HOLD_MS] for the keys and Android's touch-and-hold
 * delay for the space bar. Every step is inside Gboard's Key long press delay slider (100 to 700 ms, 300 by
 * default); Very short (#3650) is for typists used to Gboard set well under 200 ms, and Custom (#4070) is that
 * slider itself, [CUSTOM_MIN]–[CUSTOM_MAX] ms in steps of [CUSTOM_STEP] (its [millis] is where it starts). */
internal enum class HoldDelay(val key: String, val millis: kotlin.Long) {
    VeryShort("very_short", 150),
    Short("short", 200),
    Default("default", KeyboardMetrics.HOLD_MS),
    Long("long", 500),
    Custom("custom", KeyboardMetrics.HOLD_MS);

    /** The keys' hold: this step's [millis], or the [custom] slider's value at Custom. */
    fun keys(custom: Int): kotlin.Long = if (this == Custom) clampCustom(custom).toLong() else millis

    /** The space bar's hold: Android's [system] touch-and-hold delay at Default, else scaled by the keys' share of
     * [KeyboardMetrics.HOLD_MS] (Android's default 400 ms becomes 200 ms at Very short, 266 ms at Short, 666 ms
     * at Long and 133 ms at Custom's 100 ms), so the space bar still waits longer than a letter. */
    fun space(system: kotlin.Long, custom: Int = KeyboardMetrics.HOLD_MS.toInt()): kotlin.Long =
        if (this == Default) system else system * keys(custom) / KeyboardMetrics.HOLD_MS

    companion object {
        const val CUSTOM_MIN = 100
        const val CUSTOM_MAX = 700
        const val CUSTOM_STEP = 10

        fun of(key: String?) = entries.firstOrNull { it.key == key } ?: Default

        /** [ms] on Custom's slider: rounded to its step and kept inside its range. */
        fun clampCustom(ms: Int) =
            (Math.round((ms - CUSTOM_MIN) / CUSTOM_STEP.toFloat()) * CUSTOM_STEP + CUSTOM_MIN).coerceIn(CUSTOM_MIN, CUSTOM_MAX)
    }
}

/** The rows one keyboard view was built with: this screen's ([KeyRows]) with their step at [share] of it (Settings ›
 * Keyboard › Height's step, or Labs › Keyboard › Custom height's percent). */
internal class KeySize private constructor(val share: Float, val rows: RowSize) {
    companion object {
        fun of(resources: Resources, share: Float) = KeySize(share, KeyboardHeight.scaled(KeyRows.of(resources), share))
    }
}
