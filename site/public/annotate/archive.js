// Compress a superseded print off the display thread. Reply even when
// the worker's canvas is unavailable so the guide can use its original.
onmessage = async ({ data:{ id, bitmap } }) => {
  let blob
  try {
    const canvas = new OffscreenCanvas(bitmap.width,bitmap.height)
    const sink = canvas.getContext('bitmaprenderer')
    if (sink) sink.transferFromImageBitmap(bitmap)
    else canvas.getContext('2d').drawImage(bitmap,0,0)
    blob = await canvas.convertToBlob()
  } catch {
    blob = null
  } finally {
    bitmap.close()
    postMessage({ id, blob })
  }
}
