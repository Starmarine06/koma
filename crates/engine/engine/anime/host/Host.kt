// Koma's anime extension host. Runs inside the same JVM as the extension engine so extensions find the
// Android compatibility layer (Application, preferences, NetworkHelper) that engine sets up. Not part of upstream.
package koma

import com.sun.net.httpserver.HttpExchange
import com.sun.net.httpserver.HttpServer
import eu.kanade.tachiyomi.animesource.AnimeCatalogueSource
import eu.kanade.tachiyomi.animesource.AnimeSource
import android.app.Application
import androidx.preference.CheckBoxPreference
import androidx.preference.EditTextPreference
import androidx.preference.ListPreference
import androidx.preference.MultiSelectListPreference
import androidx.preference.Preference
import androidx.preference.PreferenceScreen
import androidx.preference.SwitchPreferenceCompat
import eu.kanade.tachiyomi.animesource.ConfigurableAnimeSource
import eu.kanade.tachiyomi.animesource.sourcePreferences
import uy.kohesive.injekt.Injekt
import uy.kohesive.injekt.api.get
import eu.kanade.tachiyomi.animesource.AnimeSourceFactory
import eu.kanade.tachiyomi.animesource.model.AnimeFilterList
import eu.kanade.tachiyomi.animesource.model.SAnime
import eu.kanade.tachiyomi.animesource.model.SEpisode
import eu.kanade.tachiyomi.animesource.model.Video
import eu.kanade.tachiyomi.animesource.online.AnimeHttpSource
import kotlinx.coroutines.runBlocking
import kotlinx.serialization.json.*
import net.dongliu.apk.parser.ApkFile
import java.io.File
import java.security.MessageDigest
import java.net.InetSocketAddress
import java.net.URLClassLoader
import java.util.concurrent.ConcurrentHashMap
import java.util.concurrent.Executors

private val sources = ConcurrentHashMap<Long, AnimeSource>()
/** Extensions-lib major version each source was built for (the major part of its version name). */
private val libVersion = ConcurrentHashMap<Long, Int>()
/** Where each source's extension came from, so it can be reloaded after a setting changes. */
private val origin = ConcurrentHashMap<Long, Pair<String, String>>()
private val screens = ConcurrentHashMap<Long, PreferenceScreen>()

private fun JsonElement?.str(k: String): String? = (this as? JsonObject)?.get(k)?.jsonPrimitive?.contentOrNull
private fun JsonElement?.int(k: String): Int? = (this as? JsonObject)?.get(k)?.jsonPrimitive?.intOrNull

private fun meta(xml: String, name: String): String? =
    Regex("""<meta-data[^>]*android:name="${Regex.escape(name)}"[^>]*android:value="([^"]*)"""").find(xml)?.groupValues?.get(1)
        ?: Regex("""<meta-data[^>]*android:value="([^"]*)"[^>]*android:name="${Regex.escape(name)}"""").find(xml)?.groupValues?.get(1)

private fun root(t: Throwable): Throwable { var c = t; while (c.cause != null && c.cause !== c) c = c.cause!!; return c }

/** Loads an extension (original APK for its manifest, converted jar for its code) and registers its sources. */
private fun load(apk: String, jar: String): JsonArray {
    val xml: String
    val pkg: String
    val lib: Int
    ApkFile(File(apk)).use {
        xml = it.manifestXml; pkg = it.apkMeta.packageName
        lib = it.apkMeta.versionName?.substringBefore('.')?.toIntOrNull() ?: 14
    }
    val classes = meta(xml, "tachiyomi.animeextension.class") ?: error("not an Aniyomi extension (no extension class declared)")
    val loader = URLClassLoader(arrayOf(File(jar).toURI().toURL()), Thread.currentThread().contextClassLoader)
    val out = mutableListOf<AnimeSource>()
    for (raw in classes.split(';').map { it.trim() }.filter { it.isNotEmpty() }) {
        val fqcn = if (raw.startsWith(".")) pkg + raw else raw
        val inst = loader.loadClass(fqcn).getDeclaredConstructor().newInstance()
        when (inst) {
            is AnimeSourceFactory -> out += inst.createSources()
            is AnimeSource -> out += inst
            else -> error("$fqcn isn't a source")
        }
    }
    out.forEach { sources[it.id] = it; libVersion[it.id] = lib; origin[it.id] = apk to jar }
    return buildJsonArray {
        out.forEach { s ->
            add(buildJsonObject { put("id", s.id.toString()); put("name", s.name); put("lang", s.lang) })
        }
    }
}

private fun anime(j: JsonElement?): SAnime = SAnime.create().also {
    it.url = j.str("url") ?: ""
    it.title = j.str("title") ?: ""
}

private fun episode(j: JsonElement?): SEpisode = SEpisode.create().also {
    it.url = j.str("url") ?: ""
    it.name = j.str("name") ?: ""
}

private fun page(p: eu.kanade.tachiyomi.animesource.model.AnimesPage) = buildJsonObject {
    put("hasNext", p.hasNextPage)
    put("items", buildJsonArray {
        p.animes.forEach { a ->
            add(buildJsonObject { put("url", a.url); put("title", a.title); put("thumbnail", a.thumbnail_url) })
        }
    })
}

private fun videoJson(v: Video) = buildJsonObject {
    put("url", v.videoUrl)
    put("quality", v.videoTitle)
    put("headers", buildJsonObject { v.headers?.let { h -> h.names().forEach { n -> put(n, h[n] ?: "") } } })
    put("subtitles", buildJsonArray { v.subtitleTracks.forEach { t -> add(buildJsonObject { put("url", t.url); put("label", t.lang) }) } })
    put("preferred", v.preferred)
    // chapters the extension knows about, so the player can offer skip buttons without a lookup
    put("skips", buildJsonArray {
        v.timestamps.forEach { t ->
            val kind = when (t.type) {
                eu.kanade.tachiyomi.animesource.model.ChapterType.Opening -> "op"
                eu.kanade.tachiyomi.animesource.model.ChapterType.Ending -> "ed"
                eu.kanade.tachiyomi.animesource.model.ChapterType.Recap -> "recap"
                eu.kanade.tachiyomi.animesource.model.ChapterType.MixedOp -> "mixed-op"
                else -> return@forEach
            }
            if (t.end > t.start) add(buildJsonObject { put("kind", kind); put("start", t.start); put("end", t.end) })
        }
    })
}

private suspend fun videos(src: AnimeSource, ep: SEpisode): List<Video> {
    val lib = libVersion[src.id] ?: 14
    val http = src as? AnimeHttpSource
    val raw: List<Video> = if (lib >= 16) {
        // lib 16+: the episode has hosters; each either carries its videos or is asked for them
        src.getHosterList(ep).flatMap { h ->
            h.videoList ?: try { src.getVideoList(h) } catch (e: Exception) {
                System.err.println("[koma-host] hoster ${h.hosterName} failed: $e"); emptyList()
            }
        }
    } else {
        src.getVideoList(ep)
    }
    // Resolve the first few so each has a direct URL (extensions may defer that step).
    return raw.take(12).mapNotNull { v ->
        try {
            when {
                http == null -> v
                lib >= 16 -> http.resolveVideo(v)
                v.videoUrl.isBlank() -> v.also { it.videoUrl = http.getVideoUrl(it) }
                else -> v
            }
        } catch (e: Exception) {
            System.err.println("[koma-host] couldn't resolve ${v.videoTitle}: $e"); null
        }
    }.filter { it.videoUrl.isNotBlank() }
}


/** Builds the source's settings screen the way the Android app would and describes each setting. */
private fun prefs(id: Long): JsonArray {
    val src = sources[id] ?: error("source isn't loaded")
    val cfg = src as? ConfigurableAnimeSource ?: return buildJsonArray {}
    val screen = PreferenceScreen(Injekt.get<Application>())
    screen.sharedPreferences = cfg.sourcePreferences()
    cfg.setupPreferenceScreen(screen)
    screens[id] = screen
    fun texts(a: Array<CharSequence>?) = buildJsonArray { a?.forEach { add(it.toString()) } }
    return buildJsonArray {
        screen.preferences.forEach { p ->
            val type = when (p) {
                is SwitchPreferenceCompat, is CheckBoxPreference -> "switch"
                is EditTextPreference -> "text"
                is ListPreference -> "list"
                is MultiSelectListPreference -> "multi"
                else -> return@forEach
            }
            add(buildJsonObject {
                put("key", p.key ?: ""); put("type", type)
                put("title", p.title?.toString() ?: ""); put("summary", p.summary?.toString())
                put("enabled", p.isEnabled); put("visible", p.visible)
                val cur = runCatching { p.currentValue }.getOrNull()
                when (p) {
                    is ListPreference -> { put("entries", texts(p.entries)); put("entryValues", texts(p.entryValues)); put("value", cur?.toString()) }
                    is MultiSelectListPreference -> {
                        put("entries", texts(p.entries)); put("entryValues", texts(p.entryValues))
                        put("value", buildJsonArray { (cur as? Set<*>)?.forEach { add(it.toString()) } })
                    }
                    is EditTextPreference -> put("value", cur?.toString() ?: "")
                    else -> put("value", (cur as? Boolean) ?: (cur?.toString()?.toBooleanStrictOrNull()) ?: false)
                }
            })
        }
    }
}

private fun setPref(id: Long, key: String, value: JsonElement?): JsonElement {
    val screen = screens[id] ?: run { prefs(id); screens[id] } ?: error("this source has no settings")
    val pref: Preference = screen.preferences.firstOrNull { it.key == key } ?: error("no such setting")
    if (!pref.isEnabled) error("that setting is turned off")
    val v: Any = when (pref) {
        is SwitchPreferenceCompat, is CheckBoxPreference -> value!!.jsonPrimitive.boolean
        is MultiSelectListPreference -> value!!.jsonArray.map { it.jsonPrimitive.content }.toSet()
        else -> value!!.jsonPrimitive.content
    }
    // like Android: the extension's listener may refuse or validate the new value
    if (pref.callChangeListener(v)) pref.saveNewValue(v)
    // sources read their settings when they are created, so make fresh ones
    origin[id]?.let { (apk, jar) -> load(apk, jar) }
    screens.remove(id)
    return JsonPrimitive("ok")
}

private fun call(body: JsonElement): JsonElement {
    val id = body.str("source")?.toLongOrNull() ?: error("missing source")
    val src = sources[id] ?: error("source isn't loaded")
    val cat = src as? AnimeCatalogueSource
    val page = body.int("page") ?: 1
    return runBlocking {
        when (val op = body.str("op")) {
            "popular" -> page((cat ?: error("not a catalogue source")).getPopularAnime(page))
            "latest" -> page((cat ?: error("not a catalogue source")).getLatestUpdates(page))
            "search" -> page((cat ?: error("not a catalogue source")).getSearchAnime(page, body.str("query") ?: "", AnimeFilterList()))
            "detail" -> {
                val a = anime((body as JsonObject)["anime"])
                val d = src.getAnimeDetails(a)
                val eps = src.getEpisodeList(a)
                buildJsonObject {
                    put("title", d.title.ifBlank { a.title })
                    put("thumbnail", d.thumbnail_url)
                    put("description", d.description)
                    put("author", d.author)
                    put("artist", d.artist)
                    put("genres", buildJsonArray { d.getGenres()?.forEach { add(it) } })
                    put("status", d.status)
                    put("episodes", buildJsonArray {
                        eps.forEach { e ->
                            add(buildJsonObject {
                                put("url", e.url); put("name", e.name); put("date", e.date_upload); put("scanlator", e.scanlator)
                                put("number", e.episode_number)
                            })
                        }
                    })
                }
            }
            "videos" -> buildJsonArray { videos(src, episode((body as JsonObject)["episode"])).forEach { add(videoJson(it)) } }
            else -> error("unknown operation $op")
        }
    }
}

/**
 * Every request must carry the launch token the app passed in KOMA_HOST_TOKEN (header X-Koma-Token).
 * Other programs on the machine, and web pages (which can't send this header cross-origin), are refused.
 */
private val hostToken: ByteArray = (System.getenv("KOMA_HOST_TOKEN") ?: error("KOMA_HOST_TOKEN is not set")).toByteArray()

private fun authorized(ex: HttpExchange): Boolean {
    val sent = ex.requestHeaders.getFirst("X-Koma-Token")?.toByteArray() ?: return false
    return MessageDigest.isEqual(sent, hostToken)
}

private fun reply(ex: HttpExchange, code: Int, body: JsonElement) {
    val bytes = body.toString().toByteArray()
    ex.responseHeaders.add("Content-Type", "application/json; charset=utf-8")
    ex.sendResponseHeaders(code, bytes.size.toLong())
    ex.responseBody.use { it.write(bytes) }
}

fun main(args: Array<String>) {
    val port = System.getProperty("koma.host.port")?.toInt() ?: error("koma.host.port is not set")
    val server = HttpServer.create(InetSocketAddress("127.0.0.1", port), 0)
    server.executor = Executors.newFixedThreadPool(8)
    server.createContext("/ping") { ex ->
        if (!authorized(ex)) reply(ex, 401, buildJsonObject { put("error", "not authorized") })
        else reply(ex, 200, JsonPrimitive("ok"))
    }
    for (path in listOf("/load", "/call", "/prefs", "/setpref")) {
        server.createContext(path) { ex ->
            if (!authorized(ex)) {
                ex.requestBody.close()
                reply(ex, 401, buildJsonObject { put("error", "not authorized") })
                return@createContext
            }
            try {
                val body = Json.parseToJsonElement(ex.requestBody.readBytes().decodeToString())
                val out = when (path) {
                    "/load" -> load(body.str("apk")!!, body.str("jar")!!)
                    "/prefs" -> prefs(body.str("source")!!.toLong())
                    "/setpref" -> setPref(body.str("source")!!.toLong(), body.str("key")!!, (body as JsonObject)["value"])
                    else -> call(body)
                }
                reply(ex, 200, out)
            } catch (t: Throwable) {
                val r = root(t)
                System.err.println("[koma-host] $path failed: $t"); t.printStackTrace()
                reply(ex, 500, buildJsonObject { put("error", (r.message ?: r.javaClass.simpleName)); put("type", r.javaClass.name) })
            }
        }
    }
    server.start()
    // Suwayomi's own bootstrap provides the Android layer. Run it last; it keeps the process alive.
    suwayomi.tachidesk.main()
}
