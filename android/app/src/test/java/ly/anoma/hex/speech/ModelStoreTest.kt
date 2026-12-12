package ly.anoma.hex.speech

import java.io.File
import java.io.FileOutputStream
import kotlin.io.path.createTempDirectory
import org.junit.Assert.assertEquals
import org.junit.Assert.assertFalse
import org.junit.Assert.assertThrows
import org.junit.Assert.assertTrue
import org.junit.Test

/** Delete download while a transfer runs: a download asked for at once starts, and the stopped transfer, still unwinding,
 * never touches the new one's part file or state. No network: the transfers are their start, file access and end. */
class ModelStoreTest {
    private val store = ModelStore.english
    private fun part(dir: File) = File(dir, store.fileName.substringBeforeLast('.') + ".part")

    @Test fun aDownloadAskedForRightAfterADeleteStartsAndTheStoppedOneLeavesItsFileAlone() {
        val dir = createTempDirectory().toFile()
        val part = part(dir)
        val old = store.begin()
        store.owned(old) { part.writeBytes(byteArrayOf(9, 9)) }
        assertTrue(store.downloading)
        store.deleteIn(dir)
        assertFalse("a delete frees the store at once", store.downloading)
        assertFalse(part.exists())
        val new = store.begin()
        store.owned(new) { part.writeBytes(byteArrayOf(1, 2, 3)) }
        // The stopped transfer can't delete, truncate or write the new one's part file.
        assertThrows(ModelStore.Deleted::class.java) { store.owned(old) { part.delete() } }
        assertThrows(ModelStore.Deleted::class.java) { store.owned(old) { FileOutputStream(part, false).close() } }
        assertEquals(3L, part.length())
        // Its end leaves the new download's file and state alone; the new one's own end frees the store.
        assertTrue(store.endedStopped(old, dir))
        assertTrue(part.exists())
        assertTrue(store.downloading)
        assertFalse(store.endedStopped(new, dir))
        assertFalse(store.downloading)
        store.deleteIn(dir)
    }

    @Test fun aStoppedTransferWithNothingAfterItClearsWhatItWroteLast() {
        val dir = createTempDirectory().toFile()
        val part = part(dir)
        val old = store.begin()
        store.deleteIn(dir)
        part.writeBytes(byteArrayOf(1)) // a last write already under way when the delete came
        assertTrue(store.endedStopped(old, dir))
        assertFalse(part.exists())
        assertEquals(ModelStore.State.Available, store.state.value)
        assertFalse(store.downloading)
    }

    @Test fun retiredFilesOfTheSameModelAreSweptWithoutTouchingOthers() {
        val dir = createTempDirectory().toFile()
        val retiredGguf = File(dir, "parakeet-tdt_ctc-110m-7dd44c74a331d788a4e5f8b16913b3feb29ced22cf5613aad0e0f6cd30516296.gguf")
        val retiredPart = File(dir, "parakeet-tdt_ctc-110m-7dd44c74a331d788a4e5f8b16913b3feb29ced22cf5613aad0e0f6cd30516296.part")
        val currentPart = part(dir)
        val otherModel = File(dir, ModelStore.small.fileName)
        val prefixSibling = File(dir, "parakeet-tdt_ctc-110m-v2-7dd44c74a331d788a4e5f8b16913b3feb29ced22cf5613aad0e0f6cd30516296.tstt")
        val nonHashNote = File(dir, "parakeet-tdt_ctc-110m-notes.txt")
        val otherData = File(dir, "clipboard.bin")
        for (f in listOf(retiredGguf, retiredPart, currentPart, otherModel, prefixSibling, nonHashNote, otherData)) {
            f.writeBytes(byteArrayOf(1, 2))
        }
        store.sweepRetiredIn(dir)
        assertFalse(retiredGguf.exists())
        assertFalse(retiredPart.exists())
        assertTrue(currentPart.exists())
        assertTrue(otherModel.exists())
        assertTrue(prefixSibling.exists())
        assertTrue(nonHashNote.exists())
        assertTrue(otherData.exists())
    }
}
