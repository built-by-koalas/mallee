import Foundation
import Testing
@testable import Mallee

@Test func homePreviewKeepsEmphasisWithoutLinksOrImages() {
    let preview = Markdown.preview("The **phone** [build](https://example.org) ![log](https://example.org/logo.png)")
    #expect(String(preview.characters) == "The phone build log")
    #expect(preview.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
    #expect(preview.runs.allSatisfy { $0.link == nil && $0.imageURL == nil })
    #expect(Markdown.preview(String(repeating: "x", count: 10_000)).characters.count <= 720)
}

// Abbreviated koala replies. Keep the original list nesting, table syntax and CLI examples.
@Test func formatsKoalaBlocksAndInlines() async throws {
    let doc = await Markdown.read("""
        ## On the phone

        - **Desktop** has `two` chats
        - **Simulator**
          - Read `main` safely
          - Send *only* to a fake
        - **Next** check links

        > Keep the desktop open.

        1. Connect
        2. Read
        """)
    #expect(!doc.shortened)
    let rows = doc.blocks.compactMap { block -> (AttributedString, Markdown.Style)? in
        if case .text(let text, let style) = block { return (text, style) }
        return nil
    }
    try #require(rows.count == 9)
    #expect(rows[0].1.heading == 2)
    #expect(rows[1].1.marker == "•" && rows[3].1.depth == 2 && rows[5].1.depth == 1)
    #expect(String(rows[1].0.characters) == "Desktop has two chats")
    #expect(rows[1].0.runs.contains { $0.inlinePresentationIntent?.contains(.stronglyEmphasized) == true })
    #expect(rows[1].0.runs.contains { $0.inlinePresentationIntent?.contains(.code) == true })
    #expect(rows[4].0.runs.contains { $0.inlinePresentationIntent?.contains(.emphasized) == true })
    #expect(rows[6].1.quote && rows[8].1.marker == "2.")
}

@Test func preservesCodeAndTableCoordinates() async throws {
    let doc = await Markdown.read("""
        | # | Check |
        |---|---|
        | 1 | **Build** |
        |   | `tests` |

        ```sh
        mallee show <file> --why "Read this"
        mallee sub read <id>    # *literal*
        ```
        """)
    try #require(doc.blocks.count == 2)
    guard case .table(let rows) = doc.blocks[0], case .code(let language, let code, false) = doc.blocks[1] else {
        Issue.record("Missing koala table or code")
        return
    }
    #expect(rows.map { $0.map { String($0.characters) } } == [["#", "Check"], ["1", "Build"], ["", "tests"]])
    #expect(language == "sh")
    #expect(code == "mallee show <file> --why \"Read this\"\nmallee sub read <id>    # *literal*")
}

@Test func onlyWebLinksSurviveUntrustedReplies() async throws {
    let doc = await Markdown.read("""
        [build](https://example.org/build) http://example.com/test
        [local](file:///tmp/example) [call](tel:123) [relative](/example) [bad](javascript:alert)
        [phish](https://example.com@other.example.com/) ![photo](https://example.org/photo.png)
        `https://github.com/org/project/pull/7` ![image](https://github.com/org/project/pull/8)
        <b>text</b>

        <img src="https://example.org/image.png">

        <script>fetch("https://example.org")</script>
        """)
    try #require(doc.blocks.count == 1)
    guard case .text(let text, _) = doc.blocks.first else { Issue.record("Missing paragraph"); return }
    #expect(text.runs.compactMap { $0.link?.absoluteString } == ["https://example.org/build", "http://example.com/test"])
    #expect(text.runs.allSatisfy { $0.imageURL == nil })
    let plain = String(text.characters)
    #expect(plain.contains("photo") && plain.contains("text") && !plain.contains("<") && !plain.contains("fetch"))
}

@Test func boundsTextAndLayoutCost() async throws {
    let long = await Markdown.read(String(repeating: "🐨", count: 500_000))
    #expect(long.shortened)
    guard case .text(let text, _) = long.blocks.first else { Issue.record("Missing bounded prefix"); return }
    #expect(text.utf8.count == 32_768)
    let many = await Markdown.read(String(repeating: "- x\n", count: 500))
    #expect(many.shortened && many.blocks.count <= 160)
    let table = await Markdown.read("| A | B |\n|---|---|\n" + String(repeating: "| x | y |\n", count: 100))
    #expect(table.shortened)
    guard case .table(let rows) = table.blocks.first else { Issue.record("Missing bounded table"); return }
    #expect(rows.count == 64)
}

@Test func extremeFormattingStillShowsTextWithinTheBlockLimit() async throws {
    let dense = await Markdown.read(String(repeating: "**x** y ", count: 300))
    guard case .text(let first, _) = dense.blocks.first else {
        Issue.record("An over-budget paragraph still needs a readable prefix")
        return
    }
    #expect(dense.shortened && String(first.characters).hasPrefix("x y "))
    let paragraphs = String(repeating: "Text\n\n", count: 159)
    for suffix in ["See [this PR](https://github.com/a/b/pull/1)", "| a | b |\n|---|---|\n| 1 | 2 |\n\nAfter"] {
        let doc = await Markdown.read(paragraphs + suffix)
        #expect(doc.shortened && doc.blocks.count == 160)
    }
}

@Test func aLinkNextToAPullRequestKeepsItsOwnDestination() async throws {
    let doc = await Markdown.read("[Fix](https://github.com/a/b/pull/1) · [CI](https://example.org/build)")
    guard case .text(let text, _) = doc.blocks.first, case .pull(let pull) = doc.blocks.last else {
        Issue.record("A link disappeared into the pull request card")
        return
    }
    #expect(text.runs.compactMap { $0.link?.host } == ["github.com", "example.org"])
    #expect(pull.detail == "a/b")
}

@Test func shortenedCodeIsNotOfferedAsACompleteCopy() async {
    let doc = await Markdown.read("```sh\n" + String(repeating: "echo example ", count: 4_000) + "\n```")
    guard case .code(_, _, true) = doc.blocks.last else { Issue.record("An incomplete script needs a warning"); return }
    #expect(doc.shortened)
}

@Test func copyNeedsAClosedFenceEvenBelowTheByteLimit() async throws {
    let fence = "```"
    for input in [fence + "sh\necho x", fence + "sh\nls\n\n", "~~~~sh\necho x\n~~~", fence + "\nls\n    " + fence, "> ~~~\n> echo x"] {
        let doc = await Markdown.read(input)
        guard case .code(_, _, true) = doc.blocks.last else { Issue.record("Unclosed fence in \(input)"); continue }
        #expect(!doc.shortened)
    }
    let indented = await Markdown.read("    ls\n\n")
    guard case .code(_, _, false) = indented.blocks.first else { Issue.record("Indented code needs no fence"); return }
    for marker in [fence, "~~~~"] {
        let prefix = marker + "sh\n", suffix = "\n" + marker
        let whole = prefix + String(repeating: "x", count: 32_768 - prefix.utf8.count - suffix.utf8.count) + suffix
        let doc = await Markdown.read(whole + "\n\nMore")
        guard case .code(_, _, false) = doc.blocks.first else { Issue.record("Closed code was disabled"); continue }
        #expect(doc.shortened)
        let cut = await Markdown.read(whole + "still code")
        guard case .code(_, _, true) = cut.blocks.first else { Issue.record("Fake closing fence at the byte limit"); continue }
    }
}
