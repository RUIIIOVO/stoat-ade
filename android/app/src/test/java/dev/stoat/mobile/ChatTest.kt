package dev.stoat.mobile

import androidx.compose.ui.text.LinkAnnotation
import androidx.compose.ui.text.TextRange
import androidx.compose.ui.text.input.TextFieldValue
import androidx.compose.ui.text.font.FontWeight
import org.commonmark.ext.gfm.tables.TableBlock
import org.commonmark.node.FencedCodeBlock
import org.commonmark.node.Heading
import org.commonmark.node.OrderedList
import org.junit.Assert.*
import org.junit.Test

class ChatTest {
    @Test
    fun responseHasHeadingsTablesListsAndLiteralCode() {
        val doc = markdownParser.parse(
            """
            ## 进度

            | 项目 | 状态 |
            | :-- | --: |
            | A | 完成 |

            2. **测试**
            3. [链接](https://example.org/)

            ```kotlin
            print("**test**")
            ```
            """.trimIndent()
        )
        val heading = doc.firstChild as Heading
        assertEquals(2, heading.level)
        val table = heading.next as TableBlock
        assertEquals("完成", inlineText(table.lastChild.firstChild.lastChild, Palette(false)).text)
        val list = table.next as OrderedList
        assertEquals(2, list.markerStartNumber)
        val first = inlineText(list.firstChild.firstChild, Palette(true))
        assertEquals(FontWeight.Bold, first.spanStyles.single().item.fontWeight)
        val code = list.next as FencedCodeBlock
        assertEquals("kotlin", code.info)
        assertEquals("print(\"**test**\")\n", code.literal)
    }

    @Test
    fun onlyWebLinksAreClickable() {
        val text = inlineText(
            markdownParser.parse(
                "[主页](https://example.org/stoat) http://example.org [本地](file:///etc/hosts) " +
                    "[脚本](javascript:alert) [命令](intent://open) `https://example.org/code`"
            ).firstChild,
            Palette(false),
        )
        assertEquals(
            listOf("https://example.org/stoat", "http://example.org"),
            text.getLinkAnnotations(0, text.length).map { (it.item as LinkAnnotation.Url).url },
        )
        assertEquals("主页 http://example.org 本地 脚本 命令 https://example.org/code", text.text)
    }

    @Test
    fun effortFollowsTheModelCapabilities() {
        val option = ModelOption("a", "A", listOf("low", "medium", "high"), "medium")
        assertEquals("high", option.effortFor("high"))
        assertEquals("medium", option.effortFor("xhigh"))
        assertEquals("low", option.copy(defaultEffort = "").effortFor("none"))
        assertEquals("", option.copy(efforts = emptyList()).effortFor("high"))
    }

    @Test
    fun workspaceUsesAvailableAgentAndLocalPreferenceBeforeHostDefault() {
        val programs = listOf("claude", "codex", "pi", "terminal")
        val host = Host("", true, programs, defaultAgent = "pi")
        val state = Workspace(hosts = listOf(host))
        val override = state.copy(prefs = Preferences(defaultAgents = mapOf("" to "claude")))
        assertEquals("claude", override.initialProgram("", programs))
        assertEquals("pi", state.initialProgram("", programs))
        assertEquals("codex", state.initialProgram("", listOf("claude", "codex")))
        assertEquals("terminal", state.initialProgram("", emptyList()))
    }

    @Test
    fun recreatedEditorReconcilesReceiptsWithoutReplacingLocalEdits() {
        val original = TextFieldValue("outbound")
        val busy = Workspace(busy = true, draft = original.text, recipient = "target")
        val settled = Workspace()
        assertEquals(original, mergeChatDraft(original, busy.draft, null, busy))
        assertEquals("", mergeChatDraft(original, busy.draft, null, settled).text)
        assertEquals("", mergeChatDraft(original, busy.draft, original.text, settled.copy(error = "unknown")).text)
        val fresh = TextFieldValue("new message")
        assertEquals(fresh, mergeChatDraft(fresh, busy.draft, original.text, settled))
        val composing = TextFieldValue("outbound", composition = TextRange(0, 3))
        assertEquals(composing, mergeChatDraft(composing, busy.draft, original.text, settled))
        val rejected = busy.copy(busy = false, error = "rejected")
        assertEquals(original, mergeChatDraft(original, busy.draft, original.text, rejected))
    }

    @Test
    fun offlineHostDoesNotFallBackToOtherComputer() {
        val local = Host("", true, listOf("codex"))
        val other = Host("remote", false, listOf("pi"))
        val w = Workspace(hosts = listOf(local, other))
        assertEquals("remote", w.newSessionHost("remote"))
        assertEquals("", w.newSessionHost(null))
        assertEquals("remote", w.copy(hosts = listOf(local)).newSessionHost("remote"))
    }

    @Test
    fun onlyTheOfficialSignInChallengeOpensInTheBrowser() {
        val code = "a0".repeat(32)
        val url = "https://api.stoatade.com/login?request=$code"
        assertTrue(validSignInURL(url))
        assertFalse(validSignInURL(url.dropLast(1)))
        assertFalse(validSignInURL(url.replace("https://", "http://")))
        assertFalse(validSignInURL(url.replace("/login", ".example.org/login")))
        assertFalse(validSignInURL("$url&next=private"))
        assertFalse(validSignInURL(url.replace(code, "1".repeat(63) + "X")))
    }
}
