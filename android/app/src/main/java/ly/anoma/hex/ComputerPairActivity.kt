package ly.anoma.hex

import android.app.Activity
import android.content.Intent
import android.os.Bundle
import ly.anoma.hex.speech.ComputerStore
import ly.anoma.hex.speech.PairingOffer

/** Opens a `hex-pair://v1` link from the QR code `hex phones pair` shows: Labs › Transcribe on my computer's pairing row
 * is filled in with its address and code, and waits for the person to tap Pair. A link that isn't one does nothing. */
class ComputerPairActivity : Activity() {
    override fun onCreate(savedInstanceState: Bundle?) {
        super.onCreate(savedInstanceState)
        val offer = intent?.dataString?.let(PairingOffer::fromLink)
        if (offer != null) {
            ComputerStore(this).offer = offer
            startActivity(Intent(this, MainActivity::class.java)
                .putExtra(MainActivity.EXTRA_PAGE, MainActivity.PAGE_LABS)
                .addFlags(Intent.FLAG_ACTIVITY_NEW_TASK or Intent.FLAG_ACTIVITY_CLEAR_TOP))
        }
        finish()
    }
}
