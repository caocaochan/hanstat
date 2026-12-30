package io.github.caocaochan.hanstat

/**
 * The part of Android's record of a native crash that says where it happened: signal, cause and the
 * crashed thread's calls. Android 12 and later keep it for the app as a protocol buffer
 * (`debuggerd/proto/tombstone.proto`). Registers, memory and logs are left out: they can hold text of a book.
 */
internal fun nativeCrashTrace(tombstone: ByteArray): String? = runCatching {
    var tid = 0L
    var signal = ""
    var abort = ""
    val causes = mutableListOf<String>()
    val threads = mutableMapOf<Long, ByteArray>()
    ProtoFields(tombstone).forEach { field, number, bytes ->
        when (field) {
            6 -> tid = number
            10 -> signal = signalText(bytes)
            14 -> abort = bytes.decodeToString()
            15 -> ProtoFields(bytes).forEach { f, _, b -> if (f == 1) causes += b.decodeToString() }
            16 -> {
                var id = 0L
                var thread = ByteArray(0)
                ProtoFields(bytes).forEach { f, n, b -> if (f == 1) id = n else if (f == 2) thread = b }
                threads[id] = thread
            }
        }
    }
    val frames = mutableListOf<String>()
    var name = ""
    ProtoFields(threads[tid] ?: return null).forEach { field, _, bytes ->
        if (field == 2) name = bytes.decodeToString()
        if (field == 4) frames += frameText(frames.size, bytes)
    }
    buildString {
        appendLine("$signal in thread $name")
        // An abort message can quote what was being worked on.
        if (abort.isNotBlank()) appendLine("Abort: ${abort.take(300)}")
        causes.forEach { appendLine("Cause: $it") }
        frames.take(40).forEach(::appendLine)
    }.trimEnd()
}.getOrNull()

private fun signalText(signal: ByteArray): String {
    var name = ""
    var code = ""
    var address: Long? = null
    ProtoFields(signal).forEach { field, number, bytes ->
        when (field) {
            2 -> name = bytes.decodeToString()
            4 -> code = bytes.decodeToString()
            9 -> address = number
        }
    }
    return "$name ($code)" + address?.let { " at 0x${it.toULong().toString(16)}" }.orEmpty()
}

private fun frameText(index: Int, frame: ByteArray): String {
    var pc = 0L
    var function = ""
    var offset = 0L
    var file = ""
    var build = ""
    ProtoFields(frame).forEach { field, number, bytes ->
        when (field) {
            1 -> pc = number
            4 -> function = bytes.decodeToString()
            5 -> offset = number
            6 -> file = bytes.decodeToString().substringAfterLast('/')
            8 -> build = bytes.decodeToString()
        }
    }
    return "#%02d %s+0x%s".format(index, file, pc.toULong().toString(16)) +
        (if (function.isEmpty()) "" else " ($function+$offset)") +
        if (build.isEmpty()) "" else " [${build.take(12)}]"
}

private val NO_BYTES = ByteArray(0)

/** Goes through the fields of one protocol buffer message: a number, or the bytes of text and nested messages. */
private class ProtoFields(private val data: ByteArray) {
    private var at = 0

    private fun varint(): Long {
        var value = 0L
        var shift = 0
        while (true) {
            val byte = data[at++].toInt()
            value = value or ((byte and 0x7f).toLong() shl shift)
            if (byte >= 0) return value
            shift += 7
            check(shift < 70) { "Not a number" }
        }
    }

    inline fun forEach(use: (field: Int, number: Long, bytes: ByteArray) -> Unit) {
        while (at < data.size) {
            val tag = varint()
            val field = (tag ushr 3).toInt()
            when ((tag and 7).toInt()) {
                0 -> use(field, varint(), NO_BYTES)
                1 -> at += 8
                2 -> {
                    val size = varint().toInt()
                    use(field, 0, data.copyOfRange(at, at + size))
                    at += size
                }
                5 -> at += 4
                else -> error("Unknown field type")
            }
        }
    }
}
