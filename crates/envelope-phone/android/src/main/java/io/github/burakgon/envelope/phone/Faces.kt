package io.github.burakgon.envelope.phone

import android.content.Context
import android.graphics.Bitmap
import android.graphics.Canvas
import android.graphics.Color
import android.graphics.Paint
import android.graphics.Typeface
import androidx.core.graphics.createBitmap

/** Those of the interface (world.ts), in the same order. */
private val COLOURS = intArrayOf(
    0xfe9b8d, 0xffd16a, 0xd393e8, 0xff8f9f, 0xe58ba8, 0xd8b592, 0xf78bb8, 0xb49ac0, 0xf3a27a, 0xffb08a, 0xf1e4c3,
    0xf2b04e, 0xc9a2f0, 0xffbe5c, 0xe6c39a, 0xe9a48f, 0xf0c15a, 0xc99be6, 0xe0b0c8, 0xd9a6d9, 0xf1c48a,
)

/** The colour that somebody has on every device: it comes out of their address. */
internal fun colourOf(address: String): Int {
    var n = -2128831035 // FNV, as the interface counts
    for (c in address.trim().lowercase().codePoints()) n = (n xor c) * 16777619
    return COLOURS[(n.toUInt() % COLOURS.size.toUInt()).toInt()] or (0xff shl 24)
}

/** The letter that stands for a name. */
internal fun letterOf(name: String): String {
    val words = if ('@' in name) emptyList() else name.trim().split(Regex("\\s+"))
    val first = words.firstOrNull { it.isNotEmpty() && Character.isLetter(it.codePointAt(0)) } ?: name.trim()
    if (first.isEmpty()) return "?"
    return String(Character.toChars(first.codePointAt(0))).uppercase()
}

/** Somebody as the interface shows them (kit/face.ts). */
internal fun face(context: Context, name: String, address: String, machine: Boolean): Bitmap {
    val size = context.resources.getDimension(android.R.dimen.notification_large_icon_width)
    val bitmap = createBitmap(size.toInt(), size.toInt())
    val canvas = Canvas(bitmap)
    val paint = Paint(Paint.ANTI_ALIAS_FLAG)
    paint.color = if (machine) Color.rgb(0x4a, 0x4a, 0x4a) else colourOf(address)
    canvas.drawCircle(size / 2, size / 2, size / 2, paint)
    paint.color = if (machine) Color.WHITE else Color.rgb(0x1d, 0x14, 0x08)
    paint.textSize = size * .43f
    paint.textAlign = Paint.Align.CENTER
    paint.typeface = Typeface.create(Typeface.DEFAULT, 650, false)
    val middle = size / 2 - (paint.ascent() + paint.descent()) / 2
    canvas.drawText(letterOf(name), size / 2, middle, paint)
    return bitmap
}
