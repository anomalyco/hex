package ly.anoma.hex.keyboard

import android.content.Context
import android.content.res.ColorStateList
import android.content.res.Configuration
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.drawable.GradientDrawable
import android.media.AudioManager
import android.text.SpannableString
import android.text.Spanned
import android.text.TextPaint
import android.text.style.ForegroundColorSpan
import android.text.style.MetricAffectingSpan
import android.text.style.RelativeSizeSpan
import android.view.ContextThemeWrapper
import android.view.Gravity
import android.view.MotionEvent
import android.view.View
import android.view.ViewConfiguration
import android.view.ViewGroup
import android.view.inputmethod.EditorInfo
import android.widget.FrameLayout
import android.widget.ImageView
import android.widget.LinearLayout
import android.widget.ScrollView
import android.widget.TextView
import androidx.core.view.children
import androidx.emoji2.emojipicker.EmojiPickerView
import ly.anoma.hex.R
import ly.anoma.hex.speech.DictationLanguage
import ly.anoma.hex.speech.LetterCase
import ly.anoma.hex.typing.KeyGrid
import ly.anoma.hex.typing.KeyPoint
import ly.anoma.hex.typing.KeyRect
import ly.anoma.hex.typing.TouchPlane
import ly.anoma.hex.typing.TypingWord
import ly.anoma.hex.useInter
import kotlin.math.roundToInt

/** The keys: three rows from the page's layout, then ?123, comma, space, period and enter. Every
 * point of the area types a key (KeyRowLayout); the bottom row stays mounted across page changes.
 * Keys that type as they lift do so in the order the fingers went down ([Rollover]). */
internal class KeyPlaneView(context: Context, private val ime: HexKeyboard, private val host: KeyboardView,
                            private val feedback: LetterFeedback, size: KeySize) : LinearLayout(context) {
    private companion object {
        /** How far (key pitches) a swipe may go from where it went down and still be a tap that slid (iPhone Hex). */
        const val SLID_TAP_REACH = 1.6
        /** The most results an emoji search shows, as iPhone Hex's. */
        const val SEARCH_RESULTS = 60
        fun Int.isLight() = (Color.red(this) * 299 + Color.green(this) * 587 + Color.blue(this) * 114) / 1000 > 128
    }
    private val density = resources.displayMetrics.density
    private fun dp(value: Int) = (value * density).roundToInt()
    private fun px(value: Float) = (value * density).roundToInt()
    private val caps = KeyCaps(context, host.paints, KeyRows.labelBase(resources),
        haptics = { ime.feedback.haptics }, clickPercent = { ime.feedback.clickPercent },
        vibrationPercent = { ime.feedback.vibrationPercent })
    private val ink = caps.ink
    private val modifier = caps.modifier
    private val quiet = caps.paints.quiet
    private val landscape = resources.configuration.orientation == Configuration.ORIENTATION_LANDSCAPE
    // Gboard's rows for this screen ([KeyRows]) at Settings › Keyboard › Height. Each key's touch target is its row's
    // full height (KeyRowLayout), so the targets, and the keycap centres the typing model and swipe read
    // (geometry()), follow the rows.
    private val rowSize = size.rows
    private val rowHeight = px(rowSize.pitch)
    private val keyHeight = px(rowSize.key)
    private val insetTop = (rowHeight - keyHeight) / 2
    private val insetBottom = rowHeight - keyHeight - insetTop
    /** One row above the bottom row, in px: its step and its keycaps', and where the keycaps sit in it. */
    private class Band(val pitch: Int, val key: Int) {
        val top = (pitch - key) / 2
        val under = pitch - key - top
    }
    private val plain = Band(rowHeight, keyHeight)
    // Labs › Keyboard › Number row: Gboard's sizes for it and for the letter rows under it ([KeyRows.withNumberRow]).
    private val numberRows = KeyRows.withNumberRow(rowSize, landscape)
    private val digitBand = Band(px(numberRows.digits.pitch), px(numberRows.digits.key))
    private val letterBand = Band(px(numberRows.letters.pitch), px(numberRows.letters.key))
    /** Whether the number row's height is above this page's keys: on the letters, and on ?123, =< and the symbol
     * pad, which have no number row (their first row is the digits) and, as Gboard's, stretch their three rows over
     * the same height, so switching pages never resizes the keyboard. A number or phone field's pad has its own. */
    private fun numberBand(page: KeyboardPage?) = page != null && page.numberRow && (page.pad == null || page.pad == Pad.Symbols)
    /** The rows above the bottom row on [page], top first. */
    private fun bands(page: KeyboardPage?): List<Band> = when {
        !numberBand(page) -> List(3) { plain }
        page!!.digits != null -> List(3) { letterBand }
        else -> {
            // ?123, =< and the symbol pad: the number row's and the three letter rows' height over three rows.
            val total = digitBand.pitch + 3 * letterBand.pitch
            List(3) { i -> val p = total / 3 + if (i < total % 3) 1 else 0; Band(p, p - (letterBand.pitch - letterBand.key)) }
        }
    }
    /** The keys above the bottom row on [page], the number row included. */
    private fun upperHeight(page: KeyboardPage?) = bands(page).sumOf { it.pitch } + if (page?.digits != null) digitBand.pitch else 0
    private val bottomExtra = px(if (landscape) KeyboardMetrics.BOTTOM_LANDSCAPE else KeyboardMetrics.BOTTOM)
    private val reach = if (landscape) 0 else px(KeyboardMetrics.ROW1_REACH)
    private val side = KeyboardMetrics.SIDE * density
    private val gap = KeyboardMetrics.GAP * density
    /** The menu's height is the keys' height for the page, the number row included, so opening it
     * never resizes the keyboard. */
    val menuHeight get() = upperHeight(current) + rowHeight + bottomExtra + reach
    private val letters = LinkedHashMap<Char, KeyCap>()
    private var grid: KeyGrid? = null
    private var pendingAccents: Runnable? = null
    private val rows = LinearLayout(context)
    private val bottom = KeyRowLayout(context, 10f, side, gap, insetTop, insetBottom + bottomExtra)
    private val modeKey: KeyCap
    private val enterKey: KeyCap
    private val enterIcon = ImageView(context)
    private val spaceKey: KeyCap
    // Labs › Keyboard › Split keyboard when unfolded ([SplitKeys]): the space bar's twin on the right half, the bottom
    // row's empty middle, and the space bar a hold waits on.
    private val spaceTwin: KeyCap
    private val bottomMiddle = SplitKeys.middleView(context)
    private var heldSpace: KeyCap
    // The cells across each split row, or null while the keys are joined; the letter rows' own cells; and how far
    // right each right-half key moved, in cells. Touches are read back in the joined rows' coordinates.
    private var splitTotal: Float? = null
    private var splitColumns = 10f
    private val splitShifts = HashMap<View, Float>()
    private var splitDrawn = false
    private var deleteKey: KeyCap? = null
    private val comma: KeyCap
    private val emojiKey: KeyCap
    private val period: KeyCap
    // SwiftKey layout's {&= page: four marks between space and enter, gone on every other page.
    private val markKeys = ArrayList<KeyCap>()
    // SwiftKey layout's held comma: the dictation its hold is about to start, and the key whose hold started one.
    private var pendingTalk: Runnable? = null
    private var talkingKey: KeyCap? = null
    // The emoji panel: AndroidX's picker where the strip and the letter rows are, then ABC, space and delete.
    private var picker: EmojiPickerView? = null
    // Labs › Keyboard › Emoji favourites: the pinned and most used emoji, in one row above the picker's grid.
    private var favourites: EmojiFavouritesRow? = null
    private val emojiBottom = KeyRowLayout(context, 10f, side, gap, insetTop, insetBottom + bottomExtra)
    var emojiOpen = false
        private set
    // Labs › Keyboard › Emoji search: the bar atop the panel that opens it, and the search itself (results and field
    // above the keys, which type into it) while it is open.
    private var searchBar: EmojiSearchBar? = null
    private var search: EmojiSearchView? = null
    val searching get() = ime.engine.emojiQuery != null
    private var searchGrow = 0
    private var searchStrip = 0
    private val roll = Rollover()
    // A slide from ?123 or shift types the key it lifts on: the keys it can type, and the one under it.
    private val slides = HashMap<KeyCap, (KeyPoint) -> Unit>()
    /** TalkBack's long click on the =< page's < key, whose held marks the key offers; only that page gets it. */
    private val commaHolds = View.OnLongClickListener { host.openAccents(LetterFeedback.symbolHolds('<'), it); true }
    private val bottomSlides = HashMap<KeyCap, (KeyPoint) -> Unit>()
    private var slidOnto: KeyCap? = null
    private val onScreen = IntArray(2)
    private val hostAt = IntArray(2)
    private var deleting = false
    private var repeated = false
    private val slop = ViewConfiguration.get(context).scaledTouchSlop
    private val spaceGesture = SpaceGesture(KeyboardMetrics.CURSOR_START * density, KeyboardMetrics.CURSOR_STEP * density, slop.toFloat())
    private var cursorSlide: CursorSlide? = null
    private var spacePoint: KeyPoint? = null
    /** Labs › Keyboard › Hold space to dictate: the space bar's hold started a dictation, which it finishes on lifting. */
    private var talkingSpace = false
    // The page the keys show; a change of shift alone relabels them in place, so a held shift key
    // stays mounted and its own finger-up ends a chord.
    private var current: KeyboardPage? = null
    private val caseKeys = ArrayList<Pair<Char, KeyCap>>()
    private var shiftIcon: ImageView? = null
    // The Labs letter-symbol setting the keys were drawn with, so a change draws them when next shown.
    private var letterSymbolsDrawn = false
    /** The space bar held still, which Labs › Keyboard › Hold space decides ([HoldSpace]): the dictation-language menu,
     * the trackpad (with a click to say so), or a dictation that goes on while the key is held. */
    private val holdSpace = Runnable {
        // Not while the emoji search is open: its keys type into the search, and a hold there is a space.
        val spaceKey = heldSpace
        if (!spaceKey.isPressed || !spaceGesture.still || searching) return@Runnable
        when (ime.feedback.holdSpace.hold) {
            HoldSpace.Hold.LanguageList -> { spaceKey.isPressed = false; spaceKey.performLongClick() }
            HoldSpace.Hold.Trackpad -> { spaceGesture.hold(); tap(context, ime.feedback.haptics, Tap.Press, ime.feedback.vibrationPercent) }
            // As the Hex key held: the key leaves the rollover, so other keys type around it, and it types no space.
            HoldSpace.Hold.Dictation -> if (ime.beginSpeech()) { talkingSpace = true; roll.up(spaceKey); clearCallout() }
        }
    }
    private val deleteGesture = DeleteGesture(KeyboardMetrics.DELETE_START * density, KeyboardMetrics.DELETE_STEP * density,
        KeyboardMetrics.DELETE_CANCEL * density, slop.toFloat())
    private var deleteSlide: DeleteSlide? = null
    /** Labs › Keyboard › Tick while sliding: a release tick for each step of a space bar or Delete slide, with Haptics on. */
    private fun slideTick() {
        if (ime.feedback.slideTicks && ime.feedback.haptics) tap(context, true, Tap.Release, ime.feedback.vibrationPercent)
    }
    // Keyboard › Swipe typing: the letter touch that may become a swipe (the latest finger down on a letter), the
    // swipe it became, and its trail over the keys.
    private var stroke: SwipeStroke? = null
    private var strokeKey: KeyCap? = null
    private var swipe: KeyboardEngine.SwipeContext? = null
    private val trail = SwipeTrail(this, (ink and 0xFFFFFF) or ((if (ink.isLight()) 0x80 else 0x66) shl 24), 6 * density)
    private val preview = SwipePreview { post(it) }
    // Labs › Keyboard › Delete words when held: the gap before the next word, or 0 while the held key repeats letters
    // (the lab off, or a field whose words can't be read, from the first repeat to the lift).
    private var wordGap = 0L
    private val repeatDelete = object : Runnable {
        override fun run() {
            if (!deleting) return
            val first = !repeated
            repeated = true
            if (first || wordGap > 0) {
                val removed = ime.engine.deleteWord()
                if (removed >= 0) {
                    if (removed > 0) tap(context, ime.feedback.haptics, Tap.Word)
                    val gap = if (first) ime.feedback.deleteWordsDelay.toLong() else wordGap
                    wordGap = HeldDeleteWords.next(gap, ime.feedback.deleteWordsSpeedup)
                    postDelayed(this, gap); return
                }
                wordGap = 0L
            }
            ime.engine.delete(); postDelayed(this, KeyboardMetrics.DELETE_REPEAT_EVERY)
        }
    }

    init {
        orientation = VERTICAL
        rows.orientation = VERTICAL
        addView(rows, LayoutParams(LayoutParams.MATCH_PARENT, LayoutParams.WRAP_CONTENT))
        addView(bottom, LayoutParams(LayoutParams.MATCH_PARENT, rowHeight + bottomExtra))
        modeKey = caps.cap(context.getString(R.string.keyboard_numbers_label), context.getString(R.string.keyboard_numbers),
            modifier, 17f, ime.engine::mode)
        modeKey.textEntry = false
        // ?123 switches pages as it goes down, as Gboard's; a slide onto a key types it and comes back.
        modeKey.setOnTouchListener { v, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN -> { roll.down(v); v.isPressed = true; endSlide(); ime.engine.mode() }
                MotionEvent.ACTION_MOVE -> slideOver(v, e)
                MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                    roll.up(v); v.isPressed = false
                    val onto = slidOnto; endSlide()
                    if (onto != null && e.actionMasked == MotionEvent.ACTION_UP && typeSlid(onto, e)) ime.engine.mode()
                }
            }
            true
        }
        comma = caps.cap(",", context.getString(R.string.keyboard_comma), modifier) { ime.engine.type(commaText(current)) }
        // On the =< page the key is <, which that page's rows have no room for, so it keeps the holds the <
        // key had there. Elsewhere it is the field's mark or a comma, a plain key as before: the long click
        // is attached only while that page shows (showPage).
        typesOnLift(comma, preview = { null },
            holds = { if (current?.more == true && current?.swiftKey == false) listOf(LetterFeedback.symbolHolds('<')) else emptyList() },
            // SwiftKey layout: held on the letters, the comma dictates as the Hex key held does.
            talks = { current?.let { it.swiftKey && !it.symbols } == true },
            type = { option -> if (option != null) ime.engine.type(option) else comma.performClick() })
        bottomSlides[comma] = { ime.engine.type(commaText(current)) }
        // Emoji on the letters; on the symbol pages Gboard's 1234 key, which opens its number pad.
        emojiKey = caps.icon(R.drawable.ic_emoji, context.getString(R.string.keyboard_emoji), caps.key,
            { if (current?.symbols == true) ime.engine.pad(Pad.Symbols) else host.openEmoji() })
        emojiKey.face.addView(TextView(context).apply {
            text = context.getString(R.string.keyboard_pad_label); setTextSize(android.util.TypedValue.COMPLEX_UNIT_DIP, 13f); useInter(500); setTextColor(ink)
            gravity = Gravity.CENTER; includeFontPadding = false; setLineSpacing(0f, 0.9f); visibility = GONE
        }, FrameLayout.LayoutParams(-1, -1))
        emojiKey.textEntry = false
        typesOnLift(emojiKey, preview = { null }, holds = { emptyList() }, type = { emojiKey.performClick() })
        fun newSpace() = caps.cap("", context.getString(R.string.keyboard_space), caps.key, 14f) {
            ime.engine.space(spacePoint, if (current?.symbols == false) geometry() else null); spacePoint = null
        }.also { k ->
            k.sound = AudioManager.FX_KEYPRESS_SPACEBAR
            k.label?.setTextColor(quiet)
            // TalkBack's long click is one action, not a hold, so it follows the choice: dictate on and off while Hold
            // space is Dictate (as the Hex key's tap does), and the language list otherwise.
            k.setOnLongClickListener {
                if (ime.feedback.holdSpace.hold == HoldSpace.Hold.Dictation) ime.toggleSpeech() else host.openLanguageMenu()
                true
            }
        }
        spaceKey = newSpace(); spaceTwin = newSpace(); heldSpace = spaceKey
        // A press that leaves the key still types its space on lifting: a quick tap that drifts must
        // never lose it. Only a slide that moved the cursor, the long press's menu, or a hold (Labs), types none.
        // Each space bar (two while split) follows its own finger.
        val spacePointers = HashMap<View, Int>()
        fun finishSpace(v: View) {
            removeCallbacks(holdSpace)
            val pressed = v.isPressed
            val slid = cursorSlide != null || spaceGesture.held
            v.isPressed = false
            cursorSlide = null
            // A hold that dictated types no space: lifting finishes the dictation, as the Hex key's lift does.
            if (talkingSpace) { talkingSpace = false; ime.finishSpeech(); return }
            val typed = pressed && (searching || spaceGesture.up())
            if (typed) v.performClick()
            if (typed && !slid) (v as KeyCap).typedOnLift()
        }
        val spaceTouch = View.OnTouchListener { v, e ->
            val spacePointer = spacePointers[v] ?: MotionEvent.INVALID_POINTER_ID
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                    if (e.actionMasked == MotionEvent.ACTION_POINTER_DOWN && roll.up(v)) finishSpace(v)
                    val idx = e.actionIndex
                    spacePointers[v] = e.getPointerId(idx); heldSpace = v as KeyCap
                    val x = e.getX(idx); val y = e.getY(idx)
                    // Another key going down while space is held types the space first, unless it moved the cursor.
                    roll.down(v) {
                        removeCallbacks(holdSpace); val typing = v.isPressed && (searching || (cursorSlide == null && !spaceGesture.held))
                        v.isPressed = false; cursorSlide = null
                        if (typing) v.performClick()
                    }
                    v.isPressed = true; cursorSlide = null; spaceGesture.down(x, y, e.eventTime)
                    spacePoint = KeyPoint((v.left + x - shiftPx(v)).toDouble(), (bottom.top - rows.top + y).toDouble())
                    if (!searching) postDelayed(holdSpace, ime.feedback.holdSpaceMillis(ViewConfiguration.getLongPressTimeout().toLong()))
                }
                MotionEvent.ACTION_MOVE -> {
                    val idx = e.findPointerIndex(spacePointer)
                    if (v.isPressed && idx >= 0 && !talkingSpace) {
                        val characters = spaceGesture.move(e.getX(idx), e.getY(idx), e.eventTime)
                        if (!spaceGesture.still) removeCallbacks(holdSpace)
                        // After a hold the trackpad starts at the first whole character, not on a drift under one.
                        if (characters != null && !searching && (characters != 0 || cursorSlide != null)) {
                            val moved = (cursorSlide ?: ime.engine.cursorSlide().also { cursorSlide = it }).moveTo(characters)
                            if (moved) slideTick()
                        }
                    }
                }
                MotionEvent.ACTION_POINTER_UP -> {
                    if (e.getPointerId(e.actionIndex) == spacePointer) {
                        spacePointers.remove(v)
                        if (roll.up(v)) finishSpace(v)
                    }
                }
                MotionEvent.ACTION_UP -> {
                    if (spacePointer != MotionEvent.INVALID_POINTER_ID) {
                        spacePointers.remove(v)
                        if (roll.up(v)) finishSpace(v)
                    }
                }
                MotionEvent.ACTION_CANCEL -> {
                    spacePointers.remove(v)
                    roll.up(v); removeCallbacks(holdSpace); v.isPressed = false; cursorSlide = null
                    if (talkingSpace) {
                        // As the Hex key's: the keyboard going away under the finger finishes, a cancel with it up discards.
                        talkingSpace = false
                        if (DictationField.cancelledHoldFinishes(ime.isInputViewShown && isShown)) ime.finishSpeech() else ime.cancelSpeech()
                    }
                }
            }
            true
        }
        spaceKey.setOnTouchListener(spaceTouch); spaceTwin.setOnTouchListener(spaceTouch)
        period = caps.cap(".", context.getString(R.string.keyboard_period), modifier) { ime.engine.type(periodText(current)) }
        // Held on the letters page, period offers Gboard's punctuation; on ?123 an ellipsis, and on =<
        // what its > holds.
        period.setOnLongClickListener {
            host.openAccents(periodHolds(current).flatten(), it); true
        }
        period.longClickLabel = context.getString(R.string.keyboard_more_characters)
        // SwiftKey layout's period on the letters: one row in its own order, and a sideways flick opens it at once.
        // Labs › Keyboard › Flick the period key does so for Gboard's rows, whose middle is a comma: they open only once
        // the finger is past the key's edge, on the ! or ? beside it, so a tap that slips on the key still types a period.
        typesOnLift(period, preview = { null }, holds = { periodHolds(current) },
            default = { when { current?.symbols != false -> 0; current?.swiftKey == true -> LetterFeedback.SWIFTKEY_PERIOD_DEFAULT
                else -> LetterFeedback.PERIOD_DEFAULT } },
            ordered = { swiftKeyLetters(current) },
            flicks = { x -> when {
                swiftKeyLetters(current) -> 0
                ime.feedback.periodFlick && current?.symbols == false ->
                    feedback.flickShift(period.face, periodHolds(current), x - period.face.left)
                else -> null
            } },
            type = { option -> if (option != null) ime.engine.type(option) else period.performClick() })
        bottomSlides[period] = { ime.engine.type(periodText(current)) }
        enterKey = caps.cap("", context.getString(R.string.keyboard_return), modifier, 17f, ime.engine::enter)
        enterKey.sound = AudioManager.FX_KEYPRESS_RETURN
        enterKey.textEntry = false
        typesOnLift(enterKey, preview = { null }, holds = { emptyList() }, type = { enterKey.performClick() })
        enterIcon.setImageResource(R.drawable.ic_enter)
        enterIcon.imageTintList = ColorStateList.valueOf(ink)
        enterKey.face.addView(enterIcon, FrameLayout.LayoutParams(dp(24), dp(24), Gravity.CENTER))
        repeat(KeyboardLetters.SWIFTKEY_BOTTOM.length) { i ->
            val mark = KeyboardLetters.SWIFTKEY_BOTTOM[i].toString()
            val k = caps.cap(mark, mark) { ime.engine.type(mark) }
            typesOnLift(k, preview = { mark }, holds = { listOf(LetterFeedback.symbolHolds(mark[0])) },
                type = { option -> if (option != null && option != mark) ime.engine.type(option) else k.performClick() })
            bottomSlides[k] = { ime.engine.type(mark) }
            k.visibility = GONE
            markKeys.add(k)
        }
        var at = 0f
        for ((key, width) in gboardBottom()) { bottom.add(key, at, width); at += width }
        for (k in markKeys) bottom.add(k, 10f, 0f)
        for (k in listOf(spaceTwin, bottomMiddle)) { bottom.add(k, 10f, 0f); k.visibility = GONE }
        // Gboard's emoji panel ends with ABC and delete; Hex puts a space bar between them.
        val letters = caps.cap(context.getString(R.string.keyboard_letters_label), context.getString(R.string.keyboard_letters),
            modifier, 17f) { host.closeEmoji(); ime.engine.letters() }
        letters.textEntry = false
        typesOnLift(letters, preview = { null }, holds = { emptyList() }, type = { letters.performClick() })
        val emojiSpace = caps.cap("", context.getString(R.string.keyboard_space), caps.key, 14f) { ime.engine.space() }
        emojiSpace.sound = AudioManager.FX_KEYPRESS_SPACEBAR
        typesOnLift(emojiSpace, preview = { null }, holds = { emptyList() }, type = { emojiSpace.performClick() })
        emojiBottom.add(letters, 0f, KeyboardMetrics.MODE)
        emojiBottom.add(emojiSpace, KeyboardMetrics.MODE, 10f - 2 * KeyboardMetrics.MODE)
        emojiBottom.add(newDeleteKey(), 10f - KeyboardMetrics.MODE, KeyboardMetrics.MODE)
        emojiBottom.visibility = GONE
        addView(emojiBottom, LayoutParams(LayoutParams.MATCH_PARENT, rowHeight + bottomExtra))
    }

    /** Gboard's bottom row, in tenths: ?123, comma, emoji, space, period, enter. */
    private fun gboardBottom() = listOf(modeKey to KeyboardMetrics.MODE, comma to KeyboardMetrics.COMMA, emojiKey to KeyboardMetrics.EMOJI,
        spaceKey to KeyboardMetrics.SPACE, period to KeyboardMetrics.PERIOD, enterKey to KeyboardMetrics.ENTER)

    /** The bottom row's keys for [page], moved and hidden in place so a finger already on one (?123 switching pages
     * as it goes down) keeps its press. Labs › Keyboard › SwiftKey layout: emoji before the comma on the letters; on
     * 123 no emoji key and a wider space; on {&= space, then its four marks, then enter. Off, Gboard's row. */
    private fun layBottom(page: KeyboardPage) {
        val marks = page.bottomMarks
        val mode = KeyboardMetrics.MODE; val enter = KeyboardMetrics.ENTER
        val keys: List<Pair<KeyCap, Float>> = when {
            !page.swiftKey -> gboardBottom()
            marks.isNotEmpty() -> listOf(modeKey to mode, spaceKey to 10f - mode - enter - marks.length) +
                markKeys.take(marks.length).map { it to 1f } + (enterKey to enter)
            page.symbols -> listOf(modeKey to mode, comma to KeyboardMetrics.COMMA, spaceKey to KeyboardMetrics.SPACE + KeyboardMetrics.EMOJI,
                period to KeyboardMetrics.PERIOD, enterKey to enter)
            else -> listOf(modeKey to mode, emojiKey to KeyboardMetrics.EMOJI, comma to KeyboardMetrics.COMMA,
                spaceKey to KeyboardMetrics.SPACE, period to KeyboardMetrics.PERIOD, enterKey to enter)
        }
        val shown = keys.mapTo(HashSet()) { it.first }
        for (k in listOf(modeKey, comma, emojiKey, spaceKey, period, enterKey) + markKeys) {
            val visibility = if (k in shown) VISIBLE else GONE
            if (k.visibility != visibility) { if (visibility == GONE) k.isPressed = false; k.visibility = visibility }
        }
        // Split: each key on its half, and the space bar on both (its twin on the right), with nothing in the middle.
        val total = splitTotal
        bottom.cells = total ?: 10f
        val spans = ArrayList<SplitKeys.Span>()
        var twinned = false
        var at = 0f
        for ((k, width) in keys) {
            val placed = if (total == null) listOf(SplitKeys.Span(at, width, 0f))
                else SplitKeys.spans(at, width, 10f, total, twin = k === spaceKey)
            bottom.place(k, placed[0].start, placed[0].width)
            if (placed[0].shift != 0f) splitShifts[k] = placed[0].shift
            placed.getOrNull(1)?.let { bottom.place(spaceTwin, it.start, it.width); splitShifts[spaceTwin] = it.shift; twinned = true }
            spans += placed; at += width
        }
        val middle = SplitKeys.middle(spans)
        middle?.let { bottom.place(bottomMiddle, it.start, it.width) }
        if (!twinned) spaceTwin.isPressed = false
        spaceTwin.visibility = if (twinned) VISIBLE else GONE
        bottomMiddle.visibility = if (middle != null) VISIBLE else GONE
        for ((i, k) in markKeys.withIndex()) marks.getOrNull(i)?.let { k.label?.text = it.toString(); k.contentDescription = it.toString() }
    }

    private fun swiftKeyLetters(page: KeyboardPage?) = page != null && page.swiftKey && !page.symbols

    /** What the period holds on [page]: Gboard's three rows on the letters (SwiftKey layout's one row there), and
     * the ellipsis on the symbol pages (=<'s > holds its own). */
    private fun periodHolds(page: KeyboardPage?): List<List<String>> = when {
        page == null || page.symbols -> listOf(LetterFeedback.symbolHolds(periodText(page)[0]))
        page.swiftKey -> LetterFeedback.swiftKeyPeriodHolds
        else -> LetterFeedback.periodHolds
    }

    private fun cased(c: Char) = current.let { page ->
        if (page != null && !page.symbols && page.shifted) LetterCase.upper(c, page.letterLayout).toString() else c.toString()
    }

    /** The bottom row's comma and period keys type the page's own ([KeyboardPage.commaText]), which is the
     * field's mark and . on the letters, , and . on ?123, and =<'s < and >. */
    private fun commaText(page: KeyboardPage?) = page?.commaText ?: ","

    private fun periodText(page: KeyboardPage?) = page?.periodText ?: "."

    /** Types a page key's own character at [p] (its touch, when the page has one): a quote key asks the
     * engine for its smart form (Labs › Keyboard › Smart quotes), and every other key types as before.
     * A long press's picked alternate goes through [KeyboardEngine.type] instead, so it inserts exactly
     * the character it shows. */
    private fun typeFromKey(text: String, g: KeyGrid?, p: KeyPoint?, aimed: Boolean = true) {
        if (text.length == 1 && (text[0] == '\'' || text[0] == '"')) ime.engine.quote(text[0])
        else if (g != null && p != null) ime.engine.letter(text, p.x, p.y, g, aimed = aimed)
        else ime.engine.type(text)
    }
    // A swipe that came back as a tap is typing its letter: where it went down says nothing of your aim.
    private var slidTap = false

    fun showPage(page: KeyboardPage) {
        val shown = current
        val letterSymbols = ime.feedback.letterSymbols
        // Shift only recases the letters and changes nothing on the symbol pages: neither draws the keys again,
        // which would drop a key a second finger is already on (typing the first of a sentence turns shift off).
        // A changed Labs letter-symbol setting draws them again, so the next showing picks it up.
        // Labs › Keyboard › Split keyboard when unfolded, on a screen as wide as a tablet's ([SplitKeys]).
        val split = ime.feedback.splitUnfolded && SplitKeys.applies(resources.configuration)
        if (shown != null && page.copy(shifted = shown.shifted, locked = shown.locked) == shown &&
            letterSymbols == letterSymbolsDrawn && split == splitDrawn) {
            current = page; if (!page.symbols) relabel(page); return
        }
        // Another kind of field in the same box (the app changed its type): the keys, not the emoji panel over them.
        if (emojiOpen && !searching) host.closeEmoji()
        current = page; letterSymbolsDrawn = letterSymbols; splitDrawn = split
        clearCallout(); endSlide(); cancelSwipe(); grid = null; letters.clear(); caseKeys.clear(); slides.clear(); shiftIcon = null
        rows.removeAllViews(); splitShifts.clear(); splitTotal = null
        page.pad?.let { showPad(page, it); return }
        bottom.visibility = VISIBLE
        val lines = page.lines
        val columns = KeyboardMetrics.columns(lines).toFloat()
        splitColumns = columns
        if (split) splitTotal = SplitKeys.total(resources.configuration.screenWidthDp.toFloat(), columns)
        layBottom(page)
        val symbols = page.symbols
        val currency = page.currency
        val letterHolds = !symbols && letterSymbols
        // Labs › Keyboard › SwiftKey layout: SwiftKey's held symbols, whether or not Symbols on letter keys is on.
        val swift = !symbols && page.swiftKey
        val side = KeyboardMetrics.sideWidth(page, lines)
        // Labs › Keyboard › Number row: the digits above the letters, in a row of their own.
        page.digits?.let { addDigitRow(it, columns) }
        val bands = bands(page)
        for ((index, line) in lines.withIndex()) {
            val band = bands[index]
            val top = if (index == 0 && page.digits == null) reach else 0
            val row = KeyRowLayout(context, splitTotal ?: columns, this.side, gap, band.top + top, band.under)
            rows.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, band.pitch + top))
            val spans = ArrayList<SplitKeys.Span>()
            // Rows 1 and 2 centre their letters; row 3's share what shift and delete leave.
            var at = if (index < 2) (columns - line.length) / 2f else 0f
            val width = if (index < 2) 1f else (columns - 2 * side) / line.length
            if (index == 2) {
                // Gboard labels the page switch =< going out and ?123 coming back.
                // SwiftKey layout's are {&= and 123.
                val switch = if (symbols) caps.cap(context.getString(when {
                        page.swiftKey -> if (page.more) R.string.keyboard_page_numbers else R.string.keyboard_page_swiftkey_symbols
                        page.more && page.arabic -> R.string.keyboard_numbers_label_arabic
                        page.more -> R.string.keyboard_numbers_label
                        else -> R.string.keyboard_page_symbols
                    }),
                    context.getString(R.string.keyboard_more_symbols), modifier, 15f, ime.engine::moreSymbols).also { key ->
                    key.textEntry = false
                    typesOnLift(key, preview = { null }, holds = { emptyList() }, type = { key.performClick() })
                }
                else caps.icon(shiftIconFor(page), shiftDescription(page), modifier, { ime.engine.shiftDown(); ime.engine.shiftUp() }).also { key ->
                    shiftIcon = key.face.getChildAt(0) as ImageView
                    // Shift acts as it goes down and again as it lifts: a chord types capitals, and a slide
                    // onto a letter types its capital (Gboard), then shift goes off.
                    key.setOnTouchListener { v, e ->
                        when (e.actionMasked) {
                            MotionEvent.ACTION_DOWN -> { roll.down(v); v.isPressed = true; endSlide(); ime.engine.shiftDown() }
                            MotionEvent.ACTION_MOVE -> if (v.isPressed) slideOver(v, e)
                            MotionEvent.ACTION_UP, MotionEvent.ACTION_CANCEL -> {
                                roll.up(v)
                                val onto = slidOnto; endSlide()
                                if (onto != null && e.actionMasked == MotionEvent.ACTION_UP) typeSlid(onto, e)
                                if (v.isPressed) { v.isPressed = false; ime.engine.shiftUp() }
                            }
                        }
                        true
                    }
                }
                place(row, columns, 0f, side, spans, twin = false) { switch }; at = side
            }
            for ((position, c) in line.withIndex()) place(row, columns, at, width, spans) {
                var touch: KeyPoint? = null
                // The letter as it was when the finger went down, so shift lifting mid-press can't change it.
                var downText: String? = null
                val tab = c == KeyboardLetters.TAB
                val click = {
                    val g = if (symbols) null else geometry()
                    val p = touch ?: g?.centres?.get(c)
                    val text = (downText ?: cased(c)).let { if (symbols || touch == null) it else likelier(c, it, touch!!) }
                    typeFromKey(text, g, p, aimed = touch != null && !slidTap)
                }
                // SwiftKey layout's {&= page has a Tab key, which types a tab.
                val k = if (tab) caps.cap(context.getString(R.string.keyboard_tab_label), context.getString(R.string.keyboard_tab), modifier, 15f, click)
                    else caps.cap(cased(c), cased(c), click = click)
                // A key on both halves of a split row is one letter: the typing model reads the left one.
                if (!symbols) { letters.putIfAbsent(c, k); caseKeys.add(c to k) }
                val digit = if (symbols) null else page.hint(index, position)
                // Gboard's top-row set is only a fallback for a row-1 letter with no home- or bottom-row
                // symbol of its own (AZERTY a and z keep @ and *); rows 2 and 3 always keep Gboard's,
                // wherever a layout draws their letters. A local currency takes $'s place on d.
                val symbol = when {
                    swift -> LetterFeedback.swiftKeySymbol(c, topRow = index == 0, currency = currency)
                    letterHolds -> LetterFeedback.letterSymbol(c, topRow = index == 0, currency = currency)
                    else -> null
                }
                k.hint(digit?.toString() ?: symbol?.toString())
                fun holds() = if (symbols) LetterFeedback.symbolHolds(c, currency)
                    else LetterFeedback.holds(cased(c).single(), page.letterLayout, digit, letterHolds,
                        topRow = index == 0, currency = currency, swiftKey = swift)
                if (holds().isNotEmpty()) {
                    k.setOnLongClickListener { host.openAccents(holds(), it); true }
                    k.longClickLabel = context.getString(R.string.keyboard_more_characters)
                }
                slides[k] = { p ->
                    val g = if (symbols) null else geometry()
                    typeFromKey(cased(c), g, p, aimed = false)
                }
                typesOnLift(k, preview = { if (tab) null else cased(c) }, holds = { listOf(holds()) }, swipes = !symbols && c.isLetter(),
                    down = { e ->
                        downText = cased(c)
                        touch = KeyPoint((k.left + e.getX(e.actionIndex) - shiftPx(k)).toDouble(), (row.top + e.getY(e.actionIndex)).toDouble())
                    },
                    type = { option ->
                        val text = downText ?: cased(c)
                        // A held alternate inserts exactly what it shows, even when it is the key's own
                        // character (the French apostrophe's straight form): it never takes the
                        // smart-quote path a plain press does.
                        if (option != null && (option != text || text == "'" || text == "\"")) {
                            val g = geometry(); val p = touch
                            if (g != null && p != null) ime.engine.letter(option, p.x, p.y, g, explicit = true) else ime.engine.type(option)
                        } else k.performClick()
                    },
                    done = { touch = null; downText = null })
                k
            }.also { at += width }
            if (index == 2) newDeleteKey().let { key -> deleteKey = key; place(row, columns, columns - side, side, spans, twin = false) { key } }
            SplitKeys.middle(spans)?.let { row.add(SplitKeys.middleView(context), it.start, it.width) }
        }
        (emojiKey.face.getChildAt(0)).visibility = if (symbols) GONE else VISIBLE
        (emojiKey.face.getChildAt(1)).visibility = if (symbols) VISIBLE else GONE
        emojiKey.contentDescription = context.getString(if (symbols) R.string.keyboard_pad else R.string.keyboard_emoji)
        modeKey.label?.text = context.getString(if (symbols) R.string.keyboard_letters_label else R.string.keyboard_numbers_label)
        // العربية (Labs › Keyboard › Arabic layout) labels the two pages as Apple's Arabic keyboard does.
        if (page.arabic) modeKey.label?.text = context.getString(
            if (symbols) R.string.keyboard_letters_label_arabic else R.string.keyboard_numbers_label_arabic)
        modeKey.contentDescription = context.getString(if (symbols) R.string.keyboard_letters else R.string.keyboard_numbers)
        val commaLabel = page.commaText
        comma.label?.text = commaLabel
        comma.labelSize = if (commaLabel == "@") 21f else 26f
        val commaHeld = page.more && !page.swiftKey
        comma.longClickLabel = if (commaHeld) context.getString(R.string.keyboard_more_characters) else null
        comma.setOnLongClickListener(if (commaHeld) commaHolds else null)
        comma.isLongClickable = commaHeld
        // SwiftKey layout: a microphone in the comma's corner says its hold dictates, as SwiftKey's does.
        comma.hintIcon(if (swiftKeyLetters(page)) R.drawable.ic_mic else null)
        comma.contentDescription = when (commaLabel) {
            "@" -> context.getString(R.string.keyboard_at)
            "/" -> context.getString(R.string.keyboard_slash)
            "," -> context.getString(R.string.keyboard_comma)
            else -> commaLabel
        }
        val periodLabel = page.periodText
        period.label?.text = periodLabel
        period.contentDescription = if (periodLabel == ".") context.getString(R.string.keyboard_period) else periodLabel
        // An app's own label, else Gboard's symbol for the editor's action.
        val label = page.enter.label
        enterKey.label?.text = label.orEmpty(); enterKey.requestLayout()
        enterIcon.setImageResource(actionIcon(page.enter.action))
        enterIcon.visibility = if (label == null) View.VISIBLE else View.GONE
        actionColors(enterKey, page)
        enterKey.contentDescription = label ?: actionLabel(page.enter.action) ?: context.getString(R.string.keyboard_return)
    }

    /** The number row: 1 to 0 across the letters' cells, with the ?123 page's digit keys' feedback,
     * pop-ups and held symbols. Shift neither changes them nor is changed by them. */
    private fun addDigitRow(digits: String, columns: Float) {
        val row = KeyRowLayout(context, splitTotal ?: columns, side, gap, digitBand.top + reach, digitBand.under)
        rows.addView(row, LayoutParams(LayoutParams.MATCH_PARENT, digitBand.pitch + reach))
        val width = columns / digits.length
        val spans = ArrayList<SplitKeys.Span>()
        for ((position, c) in digits.withIndex()) place(row, columns, position * width, width, spans) {
            val text = c.toString()
            val k = caps.cap(text, text) { ime.engine.type(text) }
            fun holds() = LetterFeedback.symbolHolds(c)
            if (holds().isNotEmpty()) {
                k.setOnLongClickListener { host.openAccents(holds(), it); true }
                k.longClickLabel = context.getString(R.string.keyboard_more_characters)
            }
            typesOnLift(k, preview = { text }, holds = { listOf(holds()) },
                type = { option -> if (option != null && option != text) ime.engine.type(option) else k.performClick() })
            k
        }
        SplitKeys.middle(spans)?.let { row.add(SplitKeys.middleView(context), it.start, it.width) }
    }

    /** Adds the key [make] gives to [row] at [start] for [width] of the joined row's [columns] cells: once, or while
     * split ([SplitKeys]) on its half, and a key across the middle on both halves (with [twin] false, on one). */
    private fun place(row: KeyRowLayout, columns: Float, start: Float, width: Float, spans: MutableList<SplitKeys.Span>,
                      twin: Boolean = true, make: () -> View) {
        val total = splitTotal ?: run { row.add(make(), start, width); return }
        for (span in SplitKeys.spans(start, width, columns, total, twin)) {
            val key = make()
            row.add(key, span.start, span.width); spans += span
            if (span.shift != 0f) splitShifts[key] = span.shift
        }
    }

    /** How far right of the joined rows [v] is drawn, in px: the split's move for a right-half key, else 0. */
    private fun shiftPx(v: View): Float = splitTotal?.let { (splitShifts[v] ?: 0f) * (width - 2 * side) / it } ?: 0f

    /** A swipe's x on the letter rows, read back in the joined rows' coordinates ([SplitKeys.joined]). */
    private fun joinedX(x: Double): Double {
        val total = splitTotal ?: return x
        val cell = (width - 2 * side) / total.toDouble()
        return side + SplitKeys.joined((x - side) / cell, splitColumns, total) * cell
    }

    /** A pad in place of the letter rows and the bottom row (Gboard's for number, phone and date fields,
     * and the number pad of its symbol page): its keys 53.3 dp tall on the letters' rows. */
    private fun showPad(page: KeyboardPage, pad: Pad) {
        bottom.visibility = GONE
        val cells = KeyPads.cells(pad)
        // With the number row on, the symbol pad's three rows take the number row's height too ([bands]).
        val steps = bands(page).map { it.pitch }
        val step = steps[0]
        val padKey = maxOf(keyHeight, step - px(KeyboardMetrics.PAD_ROW_GAP))
        val top = (step - padKey) / 2; val under = step - padKey - top
        val lines = KeyPads.rows(pad)
        // The symbol pad's operators stand in one column beside its first three rows.
        val block = if (pad == Pad.Symbols) PadBlock(cells, reach + top, under).also {
            rows.addView(it, LayoutParams(LayoutParams.MATCH_PARENT, upperHeight(page) + reach))
        } else null
        for ((index, line) in lines.withIndex()) {
            val first = index == 0; val last = index == lines.lastIndex
            // The symbol pad ends on the letters' bottom row, as Gboard's does.
            val t = if (last && pad == Pad.Symbols) insetTop else top
            val b = if (last && pad == Pad.Symbols) insetBottom else under
            val row = KeyRowLayout(context, cells, side, gap, t + (if (first) reach else 0), b + (if (last) bottomExtra else 0))
            val height = (if (last) rowHeight else steps.getOrElse(index) { step }) + (if (first) reach else 0) + (if (last) bottomExtra else 0)
            (if (block != null && !last) block.lines else rows).addView(row, LayoutParams(LayoutParams.MATCH_PARENT, height))
            for (key in line) row.add(padKeyView(key, page), key.start, key.width)
        }
    }

    private fun padKeyView(key: PadKey, page: KeyboardPage): KeyCap {
        val fill = if (key.modifier) modifier else caps.key
        val label = if (key.word != 0) context.getString(key.word) else key.label
        val k = when (key.action) {
            PadAction.Delete -> return newDeleteKey()
            PadAction.Space -> caps.icon(R.drawable.ic_space, context.getString(R.string.keyboard_space), fill, { ime.engine.space() })
                .also { it.sound = AudioManager.FX_KEYPRESS_SPACEBAR }
            PadAction.Enter -> (page.enter.label?.let { caps.cap(it, it, fill, 17f, ime.engine::enter) }
                ?: caps.icon(actionIcon(page.enter.action), actionLabel(page.enter.action) ?: context.getString(R.string.keyboard_return),
                    fill, ime.engine::enter)).also { it.sound = AudioManager.FX_KEYPRESS_RETURN; actionColors(it, page, fill) }
            else -> caps.cap(label, padDescription(key, label), fill, when { key.word != 0 -> 17f; label.length > 1 -> 21f; else -> 26f }) { act(key.action) }
        }
        // A phone digit's letters beside it, small and quiet, as Gboard's.
        key.letters?.let { letters ->
            k.label?.text = SpannableString("$label  $letters").apply {
                setSpan(RelativeSizeSpan(0.46f), label.length, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                setSpan(ForegroundColorSpan(quiet), label.length, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
                setSpan(Centred, label.length, length, Spanned.SPAN_EXCLUSIVE_EXCLUSIVE)
            }
        }
        k.textEntry = key.action is PadAction.Text || key.action == PadAction.Space
        key.hold?.let { held ->
            k.setOnLongClickListener { ime.engine.type(held); true }
            k.longClickLabel = context.getString(R.string.keyboard_type_held, held)
        }
        typesOnLift(k, preview = { null }, holds = { key.hold?.let { listOf(listOf(it)) } ?: emptyList() },
            type = { option -> if (option != null) ime.engine.type(option) else k.performClick() })
        return k
    }
    // What TalkBack calls a pad's switches; other keys are their own label.
    private fun padDescription(key: PadKey, label: String) = when (val action = key.action) {
        is PadAction.Go -> context.getString(if (action.pad == Pad.PhoneSymbols) R.string.keyboard_phone_symbols else R.string.keyboard_phone_keypad)
        PadAction.Letters -> context.getString(R.string.keyboard_letters)
        PadAction.SymbolsPage -> context.getString(R.string.keyboard_symbols)
        else -> label
    }
    /** Small letters beside a big digit sit at its middle, not on its baseline. */
    private object Centred : MetricAffectingSpan() {
        private fun raise(paint: TextPaint) { paint.baselineShift -= (paint.textSize * 0.62f).roundToInt() }
        override fun updateDrawState(paint: TextPaint) = raise(paint)
        override fun updateMeasureState(paint: TextPaint) = raise(paint)
    }
    private fun act(action: PadAction) = when (action) {
        is PadAction.Text -> ime.engine.type(action.text)
        is PadAction.Go -> ime.engine.pad(action.pad)
        PadAction.Letters -> ime.engine.letters()
        PadAction.SymbolsPage -> ime.engine.symbolsPage()
        PadAction.Space -> ime.engine.space()
        PadAction.Enter -> ime.engine.enter()
        PadAction.Delete -> ime.engine.delete()
    }

    /** The symbol pad's first three rows with its operator column laid over their first cells: one
     * pill of the modifier colour that scrolls, four operators showing, as Gboard's. */
    private inner class PadBlock(private val cells: Float, private val top: Int, private val under: Int) : FrameLayout(context) {
        val lines = LinearLayout(context).apply { orientation = VERTICAL }
        private val column = ScrollView(context).apply {
            background = GradientDrawable().apply { cornerRadius = KeyboardMetrics.CORNER * density; setColor(modifier) }
            clipToOutline = true; isVerticalScrollBarEnabled = false; overScrollMode = OVER_SCROLL_NEVER
        }
        private val items = LinearLayout(context).apply { orientation = VERTICAL }
        init {
            addView(lines, LayoutParams(-1, -1)); addView(column); column.addView(items)
            for (op in KeyPads.operators) {
                val k = caps.cap(op, op, Color.TRANSPARENT, 21f) { ime.engine.type(op) }
                typesOnLift(k, preview = { null }, holds = { emptyList() }, type = { k.performClick() })
                items.addView(k)
            }
        }
        private fun cell() = (measuredWidth - 2 * side) / cells
        override fun onMeasure(widthMeasureSpec: Int, heightMeasureSpec: Int) {
            super.onMeasure(widthMeasureSpec, heightMeasureSpec)
            val w = ((side + 1.5f * cell() - gap / 2) - (side + gap / 2)).roundToInt()
            val h = measuredHeight - top - under
            for (i in 0 until items.childCount) items.getChildAt(i).layoutParams = LinearLayout.LayoutParams(w, h / 4)
            column.measure(MeasureSpec.makeMeasureSpec(w, MeasureSpec.EXACTLY), MeasureSpec.makeMeasureSpec(h, MeasureSpec.EXACTLY))
        }
        override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
            lines.layout(0, 0, r - l, b - t)
            val left = (side + gap / 2).roundToInt()
            column.layout(left, top, left + column.measuredWidth, top + column.measuredHeight)
        }
    }

    /** Delete: a lifted press deletes once; held still it repeats, slid left it selects words to delete. */
    private fun newDeleteKey(): KeyCap = caps.icon(R.drawable.ic_delete, context.getString(R.string.keyboard_delete), modifier, ime.engine::delete).also { k ->
        k.sound = AudioManager.FX_KEYPRESS_DELETE
        var deletePointer = MotionEvent.INVALID_POINTER_ID
        fun lift(typing: Boolean) {
            removeCallbacks(repeatDelete); val pressed = k.isPressed; k.isPressed = false
            val slide = deleteSlide
            when {
                slide != null -> if (slide.words > 0) ime.engine.deleteSelection()
                typing && deleting && !repeated && deleteGesture.tap -> k.performClick()
            }
            if (typing && pressed && slide == null) k.typedOnLift()
            deleting = false; deleteSlide = null
        }
        k.setOnTouchListener { v, e ->
            when (e.actionMasked) {
                MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                    if (e.actionMasked == MotionEvent.ACTION_POINTER_DOWN && roll.up(v)) lift(typing = true)
                    val idx = e.actionIndex
                    deletePointer = e.getPointerId(idx)
                    roll.down(v) { lift(typing = true) }
                    repeated = false; deleting = true; v.isPressed = true; deleteSlide = null
                    deleteGesture.down(e.getX(idx))
                    postDelayed(repeatDelete, KeyboardMetrics.DELETE_REPEAT_DELAY)
                }
                MotionEvent.ACTION_MOVE -> {
                    val idx = e.findPointerIndex(deletePointer)
                    if (deleting && idx >= 0) {
                        val words = deleteGesture.move(e.getX(idx))
                        if (words > 0 && deleteSlide == null && !repeated) {
                            removeCallbacks(repeatDelete)
                            deleteSlide = ime.engine.deleteSlide()
                        }
                        // A thumb that drifted off the key stops the repeat before it starts; once it repeats, only the
                        // lift or the cancel does (a finger held on a key moves a little).
                        if (!repeated && !deleteGesture.still) removeCallbacks(repeatDelete)
                        if (deleteSlide?.select(words) == true) slideTick()
                    }
                }
                MotionEvent.ACTION_POINTER_UP -> {
                    if (e.getPointerId(e.actionIndex) == deletePointer) {
                        deletePointer = MotionEvent.INVALID_POINTER_ID
                        if (roll.up(v)) lift(typing = true)
                    }
                }
                MotionEvent.ACTION_UP -> {
                    if (deletePointer != MotionEvent.INVALID_POINTER_ID) {
                        deletePointer = MotionEvent.INVALID_POINTER_ID
                        if (roll.up(v)) lift(typing = true)
                    }
                }
                MotionEvent.ACTION_CANCEL -> {
                    deletePointer = MotionEvent.INVALID_POINTER_ID
                    roll.up(v); removeCallbacks(repeatDelete); deleting = false; v.isPressed = false
                    deleteSlide?.select(0); deleteSlide = null
                }
            }
            true
        }
    }

    /** The emoji panel opens in place of the letter rows and the strip above them ([extra]), and grows as
     * Gboard's does (124 dp above the keys), as long as the keyboard stays within 60% of the screen (two
     * thirds turned). One picker for the keys' life, hidden while closed: a new one per opening was never
     * collected (its emoji are drawn into bitmaps, about 5 MB a panel). Each opening hands it the recents
     * again, which redraws its Recently used row, and starts it at the top, as a new picker did. */
    fun openEmoji(extra: Int) {
        if (searching) { endSearch(); return }
        cancelGestures()
        val keyboard = height + extra // the keys' and the strip's height as they are
        // Turned, the screen is short: the panel may take up to two thirds of it, with smaller cells.
        val share = if (landscape) 0.67f else 0.6f
        val grow = minOf(px(KeyboardMetrics.EMOJI_GROW), (resources.displayMetrics.heightPixels * share).toInt() - keyboard).coerceAtLeast(0)
        // With the number row on, the panel takes its place too, so the keyboard keeps its height.
        val height = upperHeight(current) + reach + extra + grow
        searchGrow = grow; searchStrip = extra
        // Labs › Keyboard › Emoji search: its bar takes the top of the panel, the grid the rest.
        val bar = if (ime.feedback.emojiSearch) px(EmojiSearchBar.HEIGHT) else 0
        val bars = searchBar ?: if (bar > 0) EmojiSearchBar(context, quiet, caps.key) { beginSearch() }.also { searchBar = it; addView(it, 0, LayoutParams(LayoutParams.MATCH_PARENT, bar)) } else null
        bars?.visibility = if (bar > 0) VISIBLE else GONE
        // Labs › Keyboard › Emoji favourites: one row of emoji above the grid, the panel's height unchanged; nothing to
        // offer yet, and the grid keeps the whole panel.
        val favs = favouritesRow(px(EmojiFavourites.HEIGHT))
        val gridHeight = height - bar - if (favs?.shown == true) px(EmojiFavourites.HEIGHT) else 0
        val p = picker?.also { it.setRecentEmojiProvider(recents); it.post { it.toTop() } } ?: EmojiPickerView(ContextThemeWrapper(context, R.style.HexEmoji)).also { p ->
            p.setRecentEmojiProvider(recents)
            p.setOnEmojiPickedListener { item ->
                // Gboard's tap as an emoji is chosen; the picker's own view plays the click.
                tap(context, ime.feedback.haptics, Tap.Press, ime.feedback.vibrationPercent)
                ime.engine.type(item.emoji)
            }
            picker = p; addView(p, headerCount(), LayoutParams(LayoutParams.MATCH_PARENT, gridHeight))
        }
        if (pickerSized != gridHeight) {
            // Square cells about Gboard's size: nine across in portrait, more when turned. The picker sizes its rows
            // from what its grid has left after two category titles.
            val cell = if (landscape) KeyboardMetrics.EMOJI_CELL_LANDSCAPE else KeyboardMetrics.EMOJI_CELL
            val columns = maxOf(9, (resources.displayMetrics.widthPixels / (cell * density)).toInt())
            p.emojiGridColumns = columns
            p.emojiGridRows = ((gridHeight - (KeyboardMetrics.EMOJI_HEADER + 2 * KeyboardMetrics.EMOJI_TITLE) * density) /
                (resources.displayMetrics.widthPixels.toFloat() / columns)).coerceAtLeast(1f)
            p.layoutParams.height = gridHeight; p.requestLayout(); pickerSized = gridHeight
        }
        rows.visibility = GONE; bottom.visibility = GONE
        p.visibility = VISIBLE; emojiBottom.visibility = VISIBLE
        emojiOpen = true
    }
    fun closeEmoji() {
        if (!emojiOpen) return
        if (searching) endSearch()
        cancelGestures()
        picker?.visibility = GONE; emojiBottom.visibility = GONE; searchBar?.visibility = GONE
        favourites?.visibility = GONE
        rows.visibility = VISIBLE; bottom.visibility = VISIBLE
        emojiOpen = false
    }
    private val recents by lazy { RecentEmoji(context) { ime.engine.learnsTyping } }

    /** Where the grid goes: after the search bar and the favourites row, the ones that are there. They are always the
     * panel's first views, so counting them gives the index. */
    private fun headerCount() = listOfNotNull(searchBar, favourites).count { it.parent === this }

    /** Labs › Keyboard › Emoji favourites' row at [height] (0: the lab is off, or there is nothing to offer yet): the
     * emoji you pinned, then the ones you use most, in the panel's first view after its search bar. A tap types one, a
     * hold pins or unpins it. */
    private fun favouritesRow(height: Int): EmojiFavouritesRow? {
        if (ime.feedback.emojiFavourites) {
            val row = favourites ?: EmojiFavouritesRow(context, quiet).also { row ->
                row.onPick = { emoji ->
                    tap(context, ime.feedback.haptics, Tap.Press, ime.feedback.vibrationPercent)
                    ime.engine.type(emoji)
                    recents.recordSelection(emoji)
                    row.show(EmojiFavourites.chips(ime.feedback.pinnedEmoji, recents.recent()))
                }
                row.onToggle = { emoji ->
                    tap(context, ime.feedback.haptics, Tap.Press, ime.feedback.vibrationPercent)
                    ime.feedback.pinnedEmoji = EmojiFavourites.toggle(ime.feedback.pinnedEmoji, emoji)
                    row.show(EmojiFavourites.chips(ime.feedback.pinnedEmoji, recents.recent()))
                }
                favourites = row
                addView(row, if (searchBar != null) 1 else 0, LayoutParams(LayoutParams.MATCH_PARENT, height))
            }
            row.show(EmojiFavourites.chips(ime.feedback.pinnedEmoji, recents.recent()))
            row.layoutParams.height = height
            row.requestLayout()
            return row
        }
        // The lab off: no pins are read and the row is gone, so the panel is the picker's alone.
        favourites?.visibility = GONE
        return null
    }

    /** Labs › Keyboard › Emoji search opens from the panel's bar: the keys come back under its field and type into it,
     * the results take the panel's extra height above it, so the keyboard keeps its height. */
    private fun beginSearch() {
        if (!emojiOpen || searching) return
        cancelGestures()
        val view = search ?: EmojiSearchView(context, ink, quiet, caps.key, pick = { emoji ->
            tap(context, ime.feedback.haptics, Tap.Press, ime.feedback.vibrationPercent)
            ime.engine.typeIntoField(emoji)
            recents.recordSelection(emoji)
        }, close = ::endSearch).also { search = it; addView(it, 0, LayoutParams(LayoutParams.MATCH_PARENT, 0)) }
        view.size(maxOf(searchGrow, px(KeyboardMetrics.EMOJI_CELL)), searchStrip)
        ime.engine.searchEmoji(EmojiQuery(changed = { refreshSearch() }, done = ::endSearch))
        ime.emojiSearchOpen(true)
        picker?.visibility = GONE; emojiBottom.visibility = GONE; searchBar?.visibility = GONE; favourites?.visibility = GONE
        view.visibility = VISIBLE; rows.visibility = VISIBLE; bottom.visibility = if (current?.pad == null) VISIBLE else GONE
        refreshSearch()
        ime.emojiSearchIndex.load { post { refreshSearch() } }
    }

    /** The search's ✕, Return or the emoji key: back to the panel, the keys typing into the app's field again. */
    private fun endSearch() {
        if (!searching) return
        cancelGestures()
        ime.engine.searchEmoji(null)
        ime.emojiSearchOpen(false)
        search?.visibility = GONE; rows.visibility = GONE; bottom.visibility = GONE
        // The panel's Recently used row again, with what the search picked.
        picker?.setRecentEmojiProvider(recents)
        picker?.visibility = VISIBLE; emojiBottom.visibility = VISIBLE; searchBar?.visibility = VISIBLE
        favourites?.visibility = if (favourites?.shown == true) VISIBLE else GONE
    }

    /** The results for the query as typed: your recent emoji first while it is empty, else the index's best matches,
     * your recent ones lifted among equals. */
    private fun refreshSearch() {
        val view = search ?: return
        val text = ime.engine.emojiQuery?.text ?: return
        val index = ime.emojiSearchIndex.index
        val recent = recents.recent()
        val emoji = when {
            index == null -> emptyList()
            text.isBlank() -> emojiStarters(recent, index, SEARCH_RESULTS)
            else -> index.search(text, SEARCH_RESULTS, searchBoost(recent))
        }
        view.show(text, emoji) { index?.name(it) }
    }
    private var pickerSized = 0
    /** The picker back at Recently used: its tab for them (the icon's clickable item), tapped. */
    private fun EmojiPickerView.toTop() {
        val name = context.getString(R.string.emoji_category_recent)
        fun tab(v: View): View? = if (v.contentDescription == name) v else (v as? ViewGroup)?.children?.firstNotNullOfOrNull(::tab)
        var item = tab(this)
        while (item != null && !item.isClickable) item = item.parent as? View
        item?.performClick()
    }

    /** Touches for a key that types as it lifts: pressed, its pop-up, after Labs › Keyboard › Hold delay ([HoldDelay]) its held
     * options to slide over, and on lifting (or when another key goes down first) [type] with the option
     * chosen, or null for the key's own. [ordered]: the held row keeps its order wherever the key is. [flicks]: a sideways slide,
     * now at this x in the key, opens the held options at once, moved sideways by what it returns (null: not yet, or
     * never), and the finger already picks among them. [talks]: held still
     * for [KeyboardMetrics.TALK_HOLD_MS], the key dictates as the Hex key held does, finished as it lifts, and types nothing (SwiftKey layout's comma). */
    private fun typesOnLift(k: KeyCap, preview: () -> String?, holds: () -> List<List<String>>, default: () -> Int = { 0 },
                            swipes: Boolean = false, down: (MotionEvent) -> Unit = {}, type: (String?) -> Unit, done: () -> Unit = {},
                            ordered: () -> Boolean = { false }, flicks: (Float) -> Int? = { null }, talks: () -> Boolean = { false }) {
        var activePointer = MotionEvent.INVALID_POINTER_ID
        var downX = 0f
        var downY = 0f
        fun finish(): Boolean {
            // The key types: its touch is no swipe any more.
            if (strokeKey === k && swipe == null) forgetStroke()
            val option = if (feedback.choosing) feedback.selected() else null
            val pressed = k.isPressed; k.isPressed = false; clearCallout()
            if (pressed) type(option)
            done()
            return pressed && option == null
        }
        fun liftPointer(v: View, e: MotionEvent) {
            when {
                talkingKey === k -> { talkingKey = null; v.isPressed = false; ime.finishSpeech(); done() }
                swipes && strokeKey === k && swipe != null -> { roll.up(k); strokeMoved(k, e); finishSwipe(); done() }
                else -> { if (strokeKey === k) forgetStroke(); if (roll.up(k) && finish()) k.typedOnLift() }
            }
        }
        k.setOnTouchListener { v, e ->
            when (e.actionMasked) {
                // A second finger on the same key is a second press: the first types now.
                MotionEvent.ACTION_DOWN, MotionEvent.ACTION_POINTER_DOWN -> {
                    // A second finger on a swiping key: the swipe's word goes in first.
                    if (e.actionMasked == MotionEvent.ACTION_POINTER_DOWN && strokeKey === k && swipe != null) { roll.up(k); finishSwipe() }
                    if (e.actionMasked == MotionEvent.ACTION_POINTER_DOWN && roll.up(k)) finish()
                    val idx = e.actionIndex
                    activePointer = e.getPointerId(idx)
                    downX = e.getX(idx)
                    downY = e.getY(idx)
                    roll.down(k) { finish() }
                    if (swipes) strokeBegan(k, e)
                    clearCallout(); v.isPressed = true
                    down(e)
                    val shown = preview()
                    if (shown != null && ime.feedback.popups && ime.previewAllowed) feedback.present(k.face, listOf(shown))
                    val options = holds()
                    if (e.actionMasked == MotionEvent.ACTION_DOWN && talks()) {
                        // The hold starts a dictation; the key leaves the rollover, so other keys type around it.
                        pendingTalk = Runnable {
                            pendingTalk = null
                            if (v.isPressed && ime.beginSpeech()) { talkingKey = k; roll.up(k); clearCallout() }
                        }
                        postDelayed(pendingTalk!!, KeyboardMetrics.TALK_HOLD_MS)
                    } else if (options.firstOrNull().isNullOrEmpty().not()) {
                        pendingAccents = Runnable {
                            if (!v.isPressed) return@Runnable
                            feedback.hold(k.face, options, default(), ordered())
                            // Labs › Keyboard › Click when a hold opens: the press's click, felt as the options appear.
                            if (ime.feedback.holdClick && ime.feedback.haptics) tap(context, true, Tap.Press, ime.feedback.vibrationPercent)
                        }
                        postDelayed(pendingAccents!!, ime.feedback.holdKeysMillis)
                    }
                }
                MotionEvent.ACTION_MOVE -> {
                    if (talkingKey === k) return@setOnTouchListener true
                    val idx = e.findPointerIndex(activePointer)
                    if (idx < 0) return@setOnTouchListener true
                    val x = e.getX(idx)
                    val y = e.getY(idx)
                    if (!feedback.choosing && Math.hypot((x - downX).toDouble(), (y - downY).toDouble()) > slop) {
                        pendingAccents?.let(::removeCallbacks); pendingAccents = null
                        pendingTalk?.let(::removeCallbacks); pendingTalk = null
                    }
                    if (swipes && strokeMoved(k, e)) return@setOnTouchListener true
                    val flick = if (!feedback.choosing && v.isPressed && kotlin.math.abs(x - downX) > slop) flicks(x) else null
                    if (flick != null) {
                        // A flick: the held options open now, with no wait and no click (the finger is already moving).
                        val options = holds()
                        if (options.firstOrNull().isNullOrEmpty().not()) {
                            pendingAccents?.let(::removeCallbacks); pendingAccents = null
                            feedback.hold(k.face, options, default(), ordered(), flick)
                        }
                    }
                    if (feedback.choosing && v.isPressed) { val (hx, hy) = inHost(v, x, y); feedback.move(hx, hy) }
                    else if (x < -slop || x > v.width + slop || y < -slop || y > v.height + slop) {
                        if (v.isPressed) clearCallout()
                        v.isPressed = false
                    }
                }
                MotionEvent.ACTION_POINTER_UP -> {
                    if (e.getPointerId(e.actionIndex) == activePointer) {
                        activePointer = MotionEvent.INVALID_POINTER_ID
                        liftPointer(v, e)
                    }
                }
                // Gboard's lighter second tick when a key types as it lifts, but not for a held option.
                MotionEvent.ACTION_UP -> {
                    if (activePointer != MotionEvent.INVALID_POINTER_ID) {
                        activePointer = MotionEvent.INVALID_POINTER_ID
                        liftPointer(v, e)
                    }
                }
                MotionEvent.ACTION_CANCEL -> {
                    activePointer = MotionEvent.INVALID_POINTER_ID
                    if (talkingKey === k) {
                        // As the Hex key's: the keyboard going away under the finger finishes, a cancel with it up discards.
                        talkingKey = null; v.isPressed = false
                        if (DictationField.cancelledHoldFinishes(ime.isInputViewShown && isShown)) ime.finishSpeech() else ime.cancelSpeech()
                        done()
                    }
                    if (strokeKey === k) cancelSwipe()
                    if (roll.up(k)) { v.isPressed = false; clearCallout(); done() }
                }
            }
            true
        }
    }

    /** A slide from ?123 or shift moved: the key under the finger shows pressed, with its pop-up. */
    private fun slideOver(from: View, e: MotionEvent) {
        val over = keyAt(e.rawX, e.rawY)?.takeIf { it !== from }
        if (over === slidOnto) return
        slidOnto?.isPressed = false; feedback.clear()
        slidOnto = over
        if (over == null) return
        over.isPressed = true
        val text = over.label?.text?.toString()
        if (!text.isNullOrEmpty() && ime.feedback.popups && ime.previewAllowed) feedback.present(over.face, listOf(text))
    }
    private fun endSlide() { slidOnto?.isPressed = false; slidOnto = null; feedback.clear() }
    /** The slide lifted on [key]: it types, with the lift point in the rows' coordinates for the spatial model. */
    private fun typeSlid(key: KeyCap, e: MotionEvent): Boolean {
        val type = slides[key] ?: bottomSlides[key] ?: return false
        rows.getLocationOnScreen(onScreen)
        type(KeyPoint((e.rawX - onScreen[0] - shiftPx(key)).toDouble(), (e.rawY - onScreen[1]).toDouble()))
        return true
    }
    private fun keyAt(x: Float, y: Float): KeyCap? {
        for (key in slides.keys + bottomSlides.keys) {
            if (!key.isShown) continue
            key.getLocationOnScreen(onScreen)
            if (x >= onScreen[0] && x < onScreen[0] + key.width && y >= onScreen[1] && y < onScreen[1] + key.height) return key
        }
        return null
    }
    /** A touch in the host's coordinates, where the pop-ups are drawn. */
    private fun inHost(v: View, x: Float, y: Float): Pair<Float, Float> {
        host.getLocationInWindow(hostAt); v.getLocationInWindow(onScreen)
        return (onScreen[0] - hostAt[0] + x) to (onScreen[1] - hostAt[1] + y)
    }

    // MARK: Swipe typing

    /** A finger went down on a letter key: it may become a swipe. */
    private fun strokeBegan(k: KeyCap, e: MotionEvent) {
        if (swipe != null) finishSwipe()
        // A stroke that can't be read is followed too, only so the strip can say why once it travels as a swipe would.
        if (!(ime.engine.swipes || ime.engine.swipeUnreadable) || geometry() == null) { forgetStroke(); return }
        val row = k.parent as View
        val x = k.left + e.getX(e.actionIndex).toDouble()
        stroke = SwipeStroke(e.getPointerId(e.actionIndex)).also { it.add(joinedX(x), row.top + e.getY(e.actionIndex).toDouble(), e.eventTime / 1000.0, x) }
        strokeKey = k
    }

    /** The finger moved: true when the touch is a swipe (now or already), which the key leaves to it. A touch becomes
     * one once it travels a key's pitch from where it went down, unless its accents already show. */
    private fun strokeMoved(k: KeyCap, e: MotionEvent): Boolean {
        val st = stroke ?: return false
        if (strokeKey !== k) return false
        val index = e.findPointerIndex(st.pointer).takeIf { it >= 0 } ?: return false
        val row = k.parent as View
        val dx = k.left.toDouble(); val dy = row.top.toDouble()
        val active = swipe != null
        for (h in 0 until e.historySize) {
            val x = dx + e.getHistoricalX(index, h); val y = dy + e.getHistoricalY(index, h)
            st.add(joinedX(x), y, e.getHistoricalEventTime(h) / 1000.0, x)
            if (active) trail.add(x.toFloat(), (y + rows.top).toFloat())
        }
        val x = dx + e.getX(index); val y = dy + e.getY(index)
        if ((e.actionMasked != MotionEvent.ACTION_UP && e.actionMasked != MotionEvent.ACTION_POINTER_UP) ||
            st.drawn[st.count - 1] != x || st.ys[st.count - 1] != y) {
            st.add(joinedX(x), y, e.eventTime / 1000.0, x)
            if (active) trail.add(x.toFloat(), (y + rows.top).toFloat())
        }
        val grid = geometry() ?: return active
        if (!active) {
            if (st.travelledPitches(grid.pitchX, grid.pitchY) <= 1.0 || feedback.choosing) return false
            val context = ime.engine.beginSwipe() ?: run { forgetStroke(); return false }
            swipe = context
            // The key no longer types: no pop-up, no accents, and another key going down ends the swipe first.
            k.isPressed = false; clearCallout()
            roll.down(k) { finishSwipe() }
            trail.begin(List(st.count) { floatArrayOf(st.drawn[it].toFloat(), (st.ys[it] + rows.top).toFloat()) })
            preview.next()
        }
        swipe?.let { s -> preview.schedule(st, s.reader, grid, s.previous) { words -> if (swipe === s) ime.engine.swipePreview(words) } }
        return true
    }

    /** The swipe's finger lifted, or another key went down: its word goes in, or a tap that slid types its letter. */
    private fun finishSwipe() {
        val st = stroke; val s = swipe; val key = strokeKey
        forgetStroke(); preview.next(); trail.fade()
        if (st == null || s == null) return
        val grid = geometry() ?: run { ime.engine.cancelSwipe(); return }
        val readings = s.reader.ranked(s.reader.decode(st.xs, st.ys, st.ts, st.count, grid, s.previous, 8).candidates)
        val letter = key?.let { slidTap(st, it, grid) }
        if (key != null && letter != null && readings.firstOrNull()?.let { startsAndEnds(it, letter) } != true) {
            // A tap that slid ("a" dragged a little too far and back): its letter goes in as a tap's would.
            ime.engine.cancelSwipe()
            slidTap = true; key.performClick(); slidTap = false
            return
        }
        ime.engine.endSwipe(readings)
    }

    /** The system took the touch away: nothing goes in. */
    private fun cancelSwipe() {
        val active = swipe != null
        forgetStroke(); preview.next()
        if (active) { trail.clear(); ime.engine.cancelSwipe() }
    }
    private fun forgetStroke() { stroke = null; strokeKey = null; swipe = null }

    /** The letter of a swipe that lifted on the key it went down on without going more than 1.6 pitches from where it
     * started (iPhone Hex's slidTapLetter), or null. */
    private fun slidTap(st: SwipeStroke, key: KeyCap, grid: KeyGrid): Char? {
        if (!st.withinPitches(SLID_TAP_REACH, grid.pitchX, grid.pitchY)) return null
        val row = key.parent as View
        val x = st.xs[st.count - 1]; val y = st.ys[st.count - 1]
        val shift = shiftPx(key)
        if (x < key.left - shift || x >= key.right - shift || y < row.top || y >= row.bottom) return null
        return caseKeys.firstOrNull { it.second === key }?.first
    }
    /** Whether [word] begins and ends on [letter]'s key ("lol" on l): a word a swipe that comes back to its key can mean. */
    private fun startsAndEnds(word: String, letter: Char): Boolean {
        fun base(c: Char) = java.text.Normalizer.normalize(c.lowercaseChar().toString(), java.text.Normalizer.Form.NFD).first()
        return word.length > 1 && base(word.first()) == letter && base(word.last()) == letter
    }

    override fun dispatchDraw(canvas: Canvas) {
        super.dispatchDraw(canvas)
        trail.draw(canvas)
    }

    private fun shiftIconFor(page: KeyboardPage) = when { page.locked -> R.drawable.ic_caps_lock; page.shifted -> R.drawable.ic_shift_on; else -> R.drawable.ic_shift }
    // As Gboard's: "Shift", "Shift enabled", "Caps lock enabled".
    private fun shiftDescription(page: KeyboardPage) = context.getString(when {
        page.locked -> R.string.keyboard_caps_lock_on; page.shifted -> R.string.keyboard_shift_on; else -> R.string.keyboard_shift
    })
    /** Shift changed and nothing else: new labels on the same keys. */
    private fun relabel(page: KeyboardPage) {
        for ((c, key) in caseKeys) { val text = cased(c); key.label?.text = text; key.contentDescription = text }
        shiftIcon?.setImageResource(shiftIconFor(page))
        (shiftIcon?.parent?.parent as? View)?.contentDescription = shiftDescription(page)
    }

    /** Labs › Key colors: in a Send, Go, Search or Done field a theme's enter key takes its action colour under a
     * white symbol or label, as iPhone Hex's; elsewhere, and always with Automatic, it is a special key. */
    private fun actionColors(enter: KeyCap, page: KeyboardPage, fill: Int = modifier) {
        if (caps.paints.color == KeyColor.Automatic) return
        val action = caps.paints.action(page.enter.action)
        enter.fill(action ?: fill, if (action != null) caps.paints.actionPressed else caps.paints.pressed)
        val tint = if (action != null) Color.WHITE else ink
        for (v in enter.face.children) when (v) {
            is ImageView -> v.imageTintList = ColorStateList.valueOf(tint)
            is TextView -> v.setTextColor(tint)
        }
    }

    private fun actionLabel(action: Int) = when (action) {
        EditorInfo.IME_ACTION_DONE -> R.string.keyboard_action_done
        EditorInfo.IME_ACTION_GO -> R.string.keyboard_action_go
        EditorInfo.IME_ACTION_NEXT -> R.string.keyboard_action_next
        EditorInfo.IME_ACTION_PREVIOUS -> R.string.keyboard_action_previous
        EditorInfo.IME_ACTION_SEARCH -> R.string.keyboard_action_search
        EditorInfo.IME_ACTION_SEND -> R.string.keyboard_action_send
        else -> null
    }?.let(context::getString)
    // Gboard's symbols (Pixel 8 emulator): ✓ done, → go, →| next, |← previous, a magnifier, send, else return.
    private fun actionIcon(action: Int) = when (action) {
        EditorInfo.IME_ACTION_DONE -> R.drawable.ic_action_done
        EditorInfo.IME_ACTION_GO -> R.drawable.ic_action_go
        EditorInfo.IME_ACTION_NEXT -> R.drawable.ic_action_next
        EditorInfo.IME_ACTION_PREVIOUS -> R.drawable.ic_action_previous
        EditorInfo.IME_ACTION_SEARCH -> R.drawable.ic_action_search
        EditorInfo.IME_ACTION_SEND -> R.drawable.ic_action_send
        else -> R.drawable.ic_enter
    }

    /** The letter a touch types: its own key's, or a neighbour's the word list makes likelier when the
     * touch is within TypingWord.REACH dp of that neighbour's touch area (never from a key's centre). */
    private fun likelier(c: Char, text: String, touch: KeyPoint): String {
        val near = HashMap<Char, Double>()
        for ((other, cap) in letters) {
            if (other == c) continue
            val row = cap.parent as View
            val shift = shiftPx(cap)
            val dx = maxOf(cap.left - shift - touch.x, 0.0, touch.x - cap.right + shift)
            val dy = maxOf(row.top - touch.y, 0.0, touch.y - row.bottom)
            val dp = Math.hypot(dx, dy) / density
            if (dp < TypingWord.REACH) near[if (text.single().isUpperCase()) LetterCase.upper(other, current?.letterLayout) else other] = dp
        }
        if (near.isEmpty()) return text
        return ime.engine.likelierLetter(text.single(), near, letters.keys).toString()
    }

    /** Each letter's drawn keycap centre, in the rows' coordinates, which the touches use too. */
    private fun capCentre(cap: KeyCap) = KeyPoint(cap.left - shiftPx(cap) + cap.paddingLeft + (cap.width - cap.paddingLeft - cap.paddingRight) / 2.0,
        (cap.parent as View).top + cap.paddingTop + (cap.height - cap.paddingTop - cap.paddingBottom) / 2.0)
    /** The space bar's keycap, in the joined rows' coordinates: both halves' bars read as the one bar. */
    private fun spaceRect(): KeyRect? {
        if (spaceKey.width == 0) return null
        val bars = listOf(spaceKey, spaceTwin).filter { it.visibility == VISIBLE && it.width > 0 }
        if (bars.isEmpty()) return null
        val top = bottom.top - rows.top + spaceKey.paddingTop.toDouble()
        return KeyRect(bars.minOf { it.left + it.paddingLeft - shiftPx(it).toDouble() }, top,
            bars.maxOf { it.right - it.paddingRight - shiftPx(it).toDouble() }, top + spaceKey.height - spaceKey.paddingTop - spaceKey.paddingBottom)
    }
    private fun geometry(): KeyGrid? {
        grid?.let { return it }
        // The pitch from the layout's own first two keys and the row under them: on AZERTY, q, w and a sit on
        // other rows (160 x -155 px instead of 107 x 155). The apostrophe is no letter for the touch model.
        val rows = KeyboardLetters.rows((current ?: return null).letterLayout)
        val first = letters[rows[0][0]] ?: return null; val next = letters[rows[0][1]] ?: return null; val below = letters[rows[1][0]] ?: return null
        if (first.width == 0 || next.left == first.left) return null
        val centres = letters.filterKeys { it.isLetter() }.mapValues { (_, cap) -> capCentre(cap) }
        val pitchX = capCentre(next).x - capCentre(first).x; val pitchY = capCentre(below).y - capCentre(first).y
        return KeyGrid(centres, pitchX, pitchY, spaceRect(), plane(rows, pitchX, pitchY)).also { grid = it }
    }
    /** The letter keys as Labs › Keyboard › Adaptive touch learns them: each keycap, its touch cell and its row. A key
     * plane is the keyboard's width in 10 dp steps, its orientation and the number row, so a phone, an unfolded
     * foldable, split screen and landscape each learn their own. */
    private fun plane(lines: List<String>, pitchX: Double, pitchY: Double): TouchPlane {
        val keys = letters.entries.filter { it.key.isLetter() }
        val caps = keys.map { (_, cap) ->
            val top = (cap.parent as View).top; val shift = shiftPx(cap)
            KeyRect((cap.left + cap.paddingLeft - shift).toDouble(), (top + cap.top + cap.paddingTop).toDouble(),
                (cap.right - cap.paddingRight - shift).toDouble(), (top + cap.bottom - cap.paddingBottom).toDouble())
        }
        val cells = keys.map { (_, cap) ->
            val top = (cap.parent as View).top; val shift = shiftPx(cap)
            KeyRect((cap.left - shift).toDouble(), (top + cap.top).toDouble(), (cap.right - shift).toDouble(), (top + cap.bottom).toDouble())
        }
        // A split keyboard learns apart from the joined one on the same screen.
        val signature = "${(width / density / 10).roundToInt()}|${if (landscape) "landscape" else "portrait"}|" +
            (if (current?.digits != null) "digits" else "") + if (splitTotal != null) "|split" else ""
        return TouchPlane(signature, keys.map { it.key }.toCharArray(), caps.toTypedArray(), cells.toTypedArray(),
            keys.map { (c, _) -> lines.indexOfFirst { c in it } }.toIntArray(), pitchX, pitchY)
    }
    override fun onLayout(changed: Boolean, l: Int, t: Int, r: Int, b: Int) {
        super.onLayout(changed, l, t, r, b)
        if (changed) grid = null
    }
    fun clearCallout() {
        pendingAccents?.let(::removeCallbacks); pendingAccents = null
        pendingTalk?.let(::removeCallbacks); pendingTalk = null
        feedback.clear()
    }
    fun refreshSpace() {
        val next = ime.preferences.options(ime.nextEnglish)
        // Translation is always from Spanish, also while Automatic listens for it among other languages.
        val label = if (next.translate) context.getString(R.string.keyboard_space_translate, DictationLanguage.Spanish.label)
            else next.spoken.label
        for (spaceKey in listOf(spaceKey, spaceTwin)) {
            spaceKey.contentDescription = context.getString(R.string.keyboard_space)
            // What TalkBack's long click does, which follows Labs › Keyboard › Hold space: dictate on and off, or the list.
            spaceKey.longClickLabel = if (ime.feedback.holdSpace.hold == HoldSpace.Hold.Dictation)
                context.getString(R.string.keyboard_space_dictate_action) else context.getString(R.string.keyboard_space_language_action, label)
            spaceKey.label?.text = label
            spaceKey.labelSize = if (next.translate) 12f else 14f
            spaceKey.requestLayout() // A longer language name is fitted to the bar again.
        }
    }
    fun flushRollover() = roll.flush()

    private fun clearPressed(group: ViewGroup) {
        for (child in group.children) {
            child.isPressed = false
            if (child is ViewGroup) clearPressed(child)
        }
    }

    fun cancelGestures() {
        cancelSwipe()
        clearCallout(); endSlide(); roll.clear()
        removeCallbacks(repeatDelete); removeCallbacks(holdSpace)
        deleteSlide?.select(0); deleteSlide = null
        cursorSlide = null; spacePoint = null
        clearPressed(rows)
        clearPressed(bottom)
        clearPressed(emojiBottom)
        // As the Hex key's: a dictation a held comma or held space started goes on, and ✓ finishes it.
        talkingKey?.isPressed = false; talkingKey = null
        talkingSpace = false
        deleting = false
        deleteKey?.isPressed = false
        ime.engine.cancelShift()
    }
    override fun onDetachedFromWindow() { cancelGestures(); super.onDetachedFromWindow() }
}
