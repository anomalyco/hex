package ly.anoma.hex

import android.os.Build
import androidx.compose.foundation.layout.Arrangement
import androidx.compose.foundation.layout.Box
import androidx.compose.foundation.layout.Column
import androidx.compose.foundation.layout.fillMaxWidth
import androidx.compose.foundation.layout.padding
import androidx.compose.foundation.text.BasicTextField
import androidx.compose.foundation.text.KeyboardOptions
import androidx.compose.runtime.Composable
import androidx.compose.runtime.LaunchedEffect
import androidx.compose.runtime.getValue
import androidx.compose.runtime.mutableStateOf
import androidx.compose.runtime.remember
import androidx.compose.runtime.rememberCoroutineScope
import androidx.compose.runtime.setValue
import androidx.compose.ui.Modifier
import androidx.compose.ui.graphics.SolidColor
import androidx.compose.ui.platform.LocalContext
import androidx.compose.ui.res.colorResource
import androidx.compose.ui.res.stringResource
import androidx.compose.ui.semantics.contentDescription
import androidx.compose.ui.semantics.semantics
import androidx.compose.ui.text.TextStyle
import androidx.compose.ui.text.input.KeyboardType
import androidx.compose.ui.unit.dp
import androidx.compose.ui.unit.sp
import kotlinx.coroutines.Dispatchers
import kotlinx.coroutines.launch
import kotlinx.coroutines.withContext
import ly.anoma.hex.speech.ComputerAddress
import ly.anoma.hex.speech.ComputerClient
import ly.anoma.hex.speech.ComputerStore
import ly.anoma.hex.speech.PairingOffer
import java.net.URI

/** Labs › Transcribe on my computer: its switch and, while it is on, pairing with a computer (typed, or prefilled from
 * a `hex-pair://` QR code link) or the paired computer, Forget, and Use only my computer. [revision] changes when the
 * preferences do. */
@Composable internal fun ComputerRows(revision: Int) {
    val context = LocalContext.current
    val store = remember { ComputerStore(context) }
    var changed by remember { mutableStateOf(0) }
    val enabled = remember(revision, changed) { store.enabled }
    val only = remember(revision, changed) { store.only }
    val computer = remember(revision, changed) { store.computer }
    Toggle(stringResource(R.string.computer_lab), stringResource(R.string.computer_lab_detail), enabled,
        noteLines = Int.MAX_VALUE) { store.enabled = it; changed++ }
    if (!enabled) return
    Rule()
    if (computer != null) {
        val host = runCatching { URI(computer.url).host }.getOrNull() ?: computer.url
        Entry(stringResource(R.string.computer_paired, host), value = stringResource(R.string.computer_forget),
            action = { store.forget(); changed++ })
        Rule()
        Toggle(stringResource(R.string.computer_only), stringResource(R.string.computer_only_detail), only,
            noteLines = Int.MAX_VALUE) { store.only = it; changed++ }
        return
    }
    val offer = remember(revision, changed) { store.offer }
    var address by remember(offer) { mutableStateOf(offer?.url.orEmpty()) }
    var code by remember(offer) { mutableStateOf(offer?.code.orEmpty()) }
    var message by remember { mutableStateOf<Int?>(null) }
    var pairing by remember { mutableStateOf(false) }
    val scope = rememberCoroutineScope()
    LaunchedEffect(offer) { if (offer != null) store.offer = null }
    Column(Modifier.padding(horizontal = 16.dp, vertical = 12.dp), verticalArrangement = Arrangement.spacedBy(10.dp)) {
        PairingField(stringResource(R.string.computer_address), address, KeyboardType.Uri) { address = it.trim() }
        PairingField(stringResource(R.string.computer_code), code, KeyboardType.Ascii) { code = it.trim() }
        message?.let { Label(stringResource(it), size = 13, muted = true, lines = Int.MAX_VALUE) }
    }
    Rule()
    Entry(stringResource(if (pairing) R.string.computer_pairing else R.string.computer_pair), value = "",
        action = if (pairing) null else ({
            when (ComputerAddress.problem(address)) {
                ComputerAddress.Problem.NotAnAddress -> message = R.string.computer_bad_address
                ComputerAddress.Problem.Unencrypted -> message = R.string.computer_unencrypted
                null -> {
                    pairing = true; message = null
                    scope.launch {
                        val result = withContext(Dispatchers.IO) {
                            ComputerClient().pair(PairingOffer(address, code), Build.MODEL ?: "Android")
                        }
                        pairing = false
                        when (result) {
                            is ComputerClient.Paired.Done -> { store.save(result.computer); changed++ }
                            ComputerClient.Paired.WrongCode -> message = R.string.computer_wrong_code
                            ComputerClient.Paired.NoCode -> message = R.string.computer_no_code
                            ComputerClient.Paired.Unreachable -> message = R.string.computer_unreachable
                        }
                    }
                }
            }
        }))
}

@Composable private fun PairingField(name: String, value: String, type: KeyboardType, change: (String) -> Unit) {
    val ink = colorResource(R.color.ink)
    Column(verticalArrangement = Arrangement.spacedBy(2.dp)) {
        Label(name, size = 13, muted = true)
        BasicTextField(value = value, onValueChange = change, singleLine = true,
            modifier = Modifier.fillMaxWidth().semantics { contentDescription = name },
            keyboardOptions = KeyboardOptions(keyboardType = type, autoCorrectEnabled = false),
            textStyle = TextStyle(color = ink, fontFamily = inter, fontSize = 16.sp),
            cursorBrush = SolidColor(ink), decorationBox = { field -> Box { field() } })
    }
}
