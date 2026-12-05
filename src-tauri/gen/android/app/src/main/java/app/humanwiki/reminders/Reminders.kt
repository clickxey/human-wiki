package app.humanwiki.reminders

// Android side of the reminder agent. Mirrors src-tauri/src/agent.rs: reads the
// unencrypted reminders.json written by the Rust core, sends at most one digest a
// day plus one notification per high-importance occasion, and records the day in
// agent.json (shared with the Rust agent so the two never both send).
//
// Strings come from the same en.json catalog the UI uses (packaged as an asset).

import android.content.Context
import org.json.JSONObject
import java.io.File
import java.time.LocalDate
import java.time.LocalTime

data class Entry(
    val notifyOn: LocalDate,
    val daysBefore: Int,
    val kind: String,
    val importance: String,
    val label: String?,
    val title: String?,
    val count: Int?,
)

data class Index(val digestTime: LocalTime, val entries: List<Entry>)

data class Notice(val title: String, val body: String, val important: Boolean)

/** Same folder Tauri uses for `app_local_data_dir` on Android. */
fun dataDir(context: Context): File = context.dataDir

fun readIndex(context: Context): Index? {
    val file = File(dataDir(context), "vault/reminders.json")
    if (!file.exists()) return null
    return try {
        val json = JSONObject(file.readText())
        if (json.optInt("format") != 1) return null
        val list = json.getJSONArray("entries")
        val entries = (0 until list.length()).map { i ->
            val e = list.getJSONObject(i)
            Entry(
                notifyOn = LocalDate.parse(e.getString("notify_on")),
                daysBefore = e.getInt("days_before"),
                kind = e.getString("kind"),
                importance = e.getString("importance"),
                label = e.optStringOrNull("label"),
                title = e.optStringOrNull("title"),
                count = if (e.isNull("count")) null else e.getInt("count"),
            )
        }
        Index(parseTime(json.optString("digest_time", "09:00")), entries)
    } catch (e: Exception) {
        null
    }
}

private fun JSONObject.optStringOrNull(key: String): String? = if (isNull(key)) null else optString(key)

fun parseTime(s: String): LocalTime = try {
    val (h, m) = s.split(":").map { it.toInt() }
    LocalTime.of(h, m)
} catch (e: Exception) {
    LocalTime.of(9, 0)
}

private const val STATE_FILE = "agent.json"

fun lastSent(context: Context): LocalDate? = try {
    val json = JSONObject(File(dataDir(context), STATE_FILE).readText())
    if (json.isNull("last_sent")) null else LocalDate.parse(json.getString("last_sent"))
} catch (e: Exception) {
    null
}

fun markSent(context: Context, day: LocalDate) {
    File(dataDir(context), STATE_FILE).writeText(JSONObject().put("last_sent", day.toString()).toString())
}

fun isDue(now: LocalTime, today: LocalDate, at: LocalTime, last: LocalDate?): Boolean =
    !now.isBefore(at) && (last == null || last.isBefore(today))

/** The translation catalog, shared with the UI and the desktop agent. */
class Messages(private val catalog: JSONObject) {
    companion object {
        fun load(context: Context): Messages =
            Messages(JSONObject(context.assets.open("en.json").bufferedReader().use { it.readText() }))
    }

    fun t(key: String, vararg vars: Pair<String, String>): String {
        val count = vars.firstOrNull { it.first == "count" }?.second?.toIntOrNull()
        val raw = catalog.opt(key)
        var text = when (raw) {
            is String -> raw
            is JSONObject -> raw.optString(if (count == 1) "one" else "other", raw.optString("other", key))
            else -> key
        }
        for ((k, v) in vars) text = text.replace("{$k}", v)
        return text
    }
}

private fun capitalize(s: String) = s.replaceFirstChar { it.uppercase() }

private const val MAX_DIGEST_LINES = 6

class Composer(private val m: Messages) {
    private fun what(e: Entry): String {
        if (e.kind == "birthday") {
            return if (e.count != null) m.t("notify.what.birthday_turns", "count" to e.count.toString())
            else m.t("notify.what.birthday")
        }
        val name = e.title ?: m.t(
            when (e.kind) {
                "anniversary" -> "notify.kind.anniversary"
                "name_day" -> "notify.kind.name_day"
                "holiday" -> "notify.kind.holiday"
                "memorial" -> "notify.kind.memorial"
                else -> "notify.kind.custom"
            }
        )
        return if (e.count != null && e.count > 0) m.t("notify.what.with_years", "title" to name, "count" to e.count.toString())
        else name
    }

    fun line(e: Entry): String {
        val what = what(e)
        return if (e.label != null) m.t("notify.line", "who" to e.label, "what" to what)
        else m.t("notify.line_generic", "what" to capitalize(what))
    }

    fun compose(index: Index, day: LocalDate): List<Notice> {
        val notices = mutableListOf<Notice>()
        val today = mutableListOf<String>()
        val soon = mutableListOf<String>()
        for (e in index.entries.filter { it.notifyOn == day }) {
            when {
                e.daysBefore == 0 && e.importance == "high" ->
                    notices += Notice(capitalize(line(e)), m.t("notify.today"), important = true)
                e.daysBefore == 0 -> today += line(e)
                else -> soon += m.t("notify.in_days", "count" to e.daysBefore.toString(), "line" to line(e))
            }
        }
        if (today.isEmpty() && soon.isEmpty()) return notices
        val title = if (today.isEmpty()) m.t("notify.title_soon")
        else m.t("notify.title_today", "count" to today.size.toString())
        var lines = today + soon
        if (lines.size > MAX_DIGEST_LINES) {
            val more = lines.size - (MAX_DIGEST_LINES - 1)
            lines = lines.take(MAX_DIGEST_LINES - 1) + m.t("notify.more", "count" to more.toString())
        }
        notices += Notice(title, lines.joinToString("\n"), important = false)
        return notices
    }
}
