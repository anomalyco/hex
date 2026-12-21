package ly.anoma.hex

import android.content.ClipboardManager
import androidx.compose.foundation.background
import androidx.compose.foundation.clickable
import androidx.compose.foundation.layout.*
import androidx.compose.foundation.shape.RoundedCornerShape
import androidx.compose.runtime.*
import androidx.compose.ui.Alignment
import androidx.compose.ui.Modifier
import androidx.compose.ui.draw.clip
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.Role
import androidx.compose.ui.text.font.FontWeight
import androidx.compose.ui.unit.dp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import ly.anoma.hex.speech.*

private sealed interface ModelLoadState {
    data object Loading : ModelLoadState
    data object Unreachable : ModelLoadState
    data class Loaded(val models: List<OpenCodeModel>) : ModelLoadState
}

/** Labs › Transcribe with OpenCode: pair an OpenCode server by pasting its pairing link, turn remote
 * transcription on or off, pick a speech model from the server's list, or forget the paired computer. */
@Composable
internal fun OpenCodePage(store: OpenCodeStore, revision: Int) {
    val context = LocalContext.current
    val scope = rememberCoroutineScope()
    val paired = remember(revision) { store.paired }
    val enabled = remember(revision) { store.enabled }
    val chosenModel = remember(revision) { store.model }

    var pending by remember { mutableStateOf<OpenCodePairingLink?>(null) }
    var pairing by remember { mutableStateOf(false) }
    var errorRes by remember { mutableStateOf<Int?>(null) }
    var forgetting by remember { mutableStateOf(false) }
    var reloadTick by remember { mutableIntStateOf(0) }
    var modelsState by remember { mutableStateOf<ModelLoadState>(ModelLoadState.Loading) }

    // Always lead with the plain disclosure that this is not on-device and costs money.
    Label(stringResource(R.string.opencode_warning), muted = true, size = 14, lines = Int.MAX_VALUE)

    if (paired == null) {
        val candidate = pending
        if (candidate == null) {
            Label(stringResource(R.string.opencode_unpaired_detail), muted = true, size = 14, lines = Int.MAX_VALUE)
            PrimaryButton(stringResource(R.string.opencode_paste_link), enabled = true) {
                errorRes = null
                val clip = context.getSystemService(ClipboardManager::class.java)?.primaryClip
                val text = if (clip != null && clip.itemCount > 0) clip.getItemAt(0).coerceToText(context)?.toString() else null
                if (text.isNullOrBlank()) {
                    errorRes = R.string.opencode_error_clipboard_empty
                } else {
                    when (val parsed = OpenCodeProtocol.parsePairingLink(text)) {
                        is PairingParseResult.Valid -> pending = parsed.link
                        PairingParseResult.NoHttpsAddress -> errorRes = R.string.opencode_error_no_https
                        PairingParseResult.Invalid -> errorRes = R.string.opencode_error_invalid_link
                    }
                }
            }
            errorRes?.let { Label(stringResource(it), size = 14, weight = FontWeight.Medium, lines = Int.MAX_VALUE) }
        } else {
            val computerName = candidate.name ?: stringResource(R.string.opencode_default_computer)
            Card {
                Entry(computerName, stringResource(R.string.opencode_pair_confirm_grant), value = "",
                    titleLines = 2, noteLines = Int.MAX_VALUE)
            }
            PrimaryButton(
                stringResource(if (pairing) R.string.opencode_pairing else R.string.opencode_pair_action),
                enabled = !pairing,
            ) {
                pairing = true
                errorRes = null
                scope.launch {
                    val result = withContext(Dispatchers.IO) { OpenCodeClient.redeem(candidate) }
                    pairing = false
                    when (result) {
                        is RedeemResult.Paired -> {
                            if (store.savePaired(result.name, result.urls, result.token)) {
                                pending = null
                                reloadTick++
                            } else {
                                errorRes = R.string.opencode_error_save
                            }
                        }
                        RedeemResult.ExpiredOrUsed -> {
                            pending = null
                            errorRes = R.string.opencode_error_expired
                        }
                        RedeemResult.ServerTooOld -> {
                            pending = null
                            errorRes = R.string.opencode_error_too_old
                        }
                        RedeemResult.Unreachable -> {
                            errorRes = R.string.opencode_error_unreachable
                        }
                    }
                }
            }
            if (!pairing) {
                Row(Modifier.fillMaxWidth(), horizontalArrangement = Arrangement.Center) {
                    Action(stringResource(R.string.opencode_cancel)) {
                        pending = null
                        errorRes = null
                    }
                }
            }
            errorRes?.let { Label(stringResource(it), size = 14, weight = FontWeight.Medium, lines = Int.MAX_VALUE) }
        }
    } else {
        LaunchedEffect(paired.name, paired.urls, reloadTick) {
            modelsState = ModelLoadState.Loading
            val token = store.token()
            modelsState = if (token == null) {
                ModelLoadState.Unreachable
            } else {
                when (val result = withContext(Dispatchers.IO) { OpenCodeClient.listModels(paired.urls, token) }) {
                    is ModelsResult.Loaded -> ModelLoadState.Loaded(result.models)
                    ModelsResult.Unreachable -> ModelLoadState.Unreachable
                }
            }
        }

        Card {
            Toggle(
                title = stringResource(R.string.opencode_use),
                note = stringResource(R.string.opencode_paired_computer, paired.name),
                on = enabled,
                noteLines = 2,
            ) { store.enabled = it }
        }

        Column(verticalArrangement = Arrangement.spacedBy(8.dp)) {
            Label(stringResource(R.string.opencode_model_heading), muted = true, size = 14,
                mod = Modifier.padding(start = 16.dp))
            Card {
                when (val state = modelsState) {
                    ModelLoadState.Loading -> {
                        Entry(stringResource(R.string.opencode_models_loading), value = "")
                    }
                    ModelLoadState.Unreachable -> {
                        if (chosenModel != null) {
                            StaticCheckedRow(chosenModel.name, stringResource(R.string.opencode_model_saved))
                            Rule()
                        }
                        Entry(
                            title = stringResource(R.string.opencode_models_error),
                            value = stringResource(R.string.model_try_again),
                            action = { reloadTick++ },
                            titleLines = 2,
                        )
                    }
                    is ModelLoadState.Loaded -> {
                        val missingSaved = chosenModel?.takeIf { saved -> state.models.none { it.sameAs(saved) } }
                        var first = true
                        if (missingSaved != null) {
                            StaticCheckedRow(missingSaved.name, stringResource(R.string.opencode_model_unavailable))
                            first = false
                        }
                        if (state.models.isEmpty()) {
                            if (!first) Rule()
                            Entry(
                                title = stringResource(R.string.opencode_models_none),
                                value = stringResource(R.string.opencode_refresh),
                                action = { reloadTick++ },
                                titleLines = 2,
                            )
                        } else {
                            state.models.forEach { item ->
                                if (!first) Rule()
                                first = false
                                Entry(
                                    title = item.name,
                                    note = item.providerID.takeIf { it != "opencode" },
                                    value = if (chosenModel?.sameAs(item) == true) "✓" else "",
                                    action = { store.model = item },
                                    titleLines = 2,
                                )
                            }
                            Rule()
                            Entry(stringResource(R.string.opencode_refresh), value = "", action = { reloadTick++ })
                        }
                    }
                }
            }
        }

        Card {
            if (forgetting) {
                Row(
                    Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(start = 16.dp, end = 4.dp),
                    verticalAlignment = Alignment.CenterVertically,
                ) {
                    Label(stringResource(R.string.opencode_forget_confirm), size = 14, lines = 3, mod = Modifier.weight(1f))
                    Action(stringResource(R.string.opencode_cancel)) { forgetting = false }
                    Action(stringResource(R.string.opencode_forget_action)) {
                        forgetting = false
                        pending = null
                        errorRes = null
                        store.forget()
                    }
                }
            } else {
                Entry(stringResource(R.string.opencode_forget), value = "", action = { forgetting = true })
            }
        }
    }
}

@Composable
private fun StaticCheckedRow(title: String, note: String) {
    Row(
        Modifier.fillMaxWidth().heightIn(min = 52.dp).padding(horizontal = 16.dp, vertical = 10.dp),
        verticalAlignment = Alignment.CenterVertically,
        horizontalArrangement = Arrangement.spacedBy(10.dp),
    ) {
        Column(Modifier.weight(1f)) {
            Label(title, weight = FontWeight.Medium, lines = 2)
            Label(note, size = 13, muted = true, lines = 2)
        }
        Label("✓", muted = true, size = 15)
    }
}

@Composable
private fun PrimaryButton(text: String, enabled: Boolean, onClick: () -> Unit) {
    Box(
        Modifier.fillMaxWidth()
            .clip(RoundedCornerShape(14.dp))
            .background(colorResource(if (enabled) R.color.ink else R.color.modifier))
            .clickable(enabled = enabled, role = Role.Button, onClick = onClick)
            .height(52.dp),
        contentAlignment = Alignment.Center,
    ) {
        Label(text, inverted = enabled, weight = FontWeight.SemiBold)
    }
}