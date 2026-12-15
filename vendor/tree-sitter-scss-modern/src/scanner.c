#include "tree_sitter/parser.h"

#include <string.h>
#include <wctype.h>

enum TokenType {
    DESCENDANT_OP,
    PSEUDO_CLASS_SELECTOR_COLON,
    ERROR_RECOVERY,
    CONCAT,
    MAP_KEY,
    SINGLE_QUOTED_MULTILINE_CONTENT,
    DOUBLE_QUOTED_MULTILINE_CONTENT,
    LIST_SPACE,
};

static inline void advance(TSLexer *lexer) { lexer->advance(lexer, false); }

static inline void skip(TSLexer *lexer) { lexer->advance(lexer, true); }

void *tree_sitter_scss_external_scanner_create() { return NULL; }

void tree_sitter_scss_external_scanner_destroy(void *payload) { (void)payload; }

void tree_sitter_scss_external_scanner_reset(void *payload) { (void)payload; }

unsigned tree_sitter_scss_external_scanner_serialize(void *payload, char *buffer) {
    (void)payload;
    (void)buffer;
    return 0;
}

void tree_sitter_scss_external_scanner_deserialize(void *payload, const char *buffer, unsigned length) {
    (void)payload;
    (void)buffer;
    (void)length;
}

// Whether `c` can appear in a name: an ASCII letter or digit, an underscore, a hyphen, or any
// non-ASCII character. `iswalnum` alone would reject non-ASCII letters under the C locale.
static inline bool is_name_char(int32_t c) {
    return (c >= '0' && c <= '9') || (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_' || c == '-' ||
           c >= 0x80;
}

static inline bool is_line_break(int32_t c) { return c == '\n' || c == '\r' || c == '\f'; }

// Consumes a CSS escape in a name, starting at its backslash. False when a line break or the end of
// the text follows, since that backslash does not start an escape.
static bool consume_name_escape(TSLexer *lexer) {
    advance(lexer);
    if (is_line_break(lexer->lookahead) || lexer->eof(lexer)) {
        return false;
    }
    if (!iswxdigit(lexer->lookahead)) {
        advance(lexer);
        return true;
    }
    for (int digits = 0; digits < 6 && iswxdigit(lexer->lookahead); digits++) {
        advance(lexer);
    }
    // One whitespace character ends a hexadecimal escape and belongs to it.
    if (lexer->lookahead == '\r') {
        advance(lexer);
        if (lexer->lookahead == '\n') {
            advance(lexer);
        }
    } else if (iswspace(lexer->lookahead)) {
        advance(lexer);
    }
    return true;
}

// Consumes the character after a backslash inside a string, taking CRLF as one.
static void consume_escaped(TSLexer *lexer) {
    if (lexer->lookahead == '\r') {
        advance(lexer);
        if (lexer->lookahead != '\n') {
            return;
        }
    }
    if (!lexer->eof(lexer)) {
        advance(lexer);
    }
}

// Bounds the recursion between interpolations and the strings nested in them.
#define MAX_INTERPOLATION_NESTING 16

static bool consume_interpolation(TSLexer *lexer, int nesting, bool *multiline);

// Consumes a string nested in an interpolation, starting at its opening quote. False when it does
// not close on its line.
static bool consume_nested_string(TSLexer *lexer, int nesting, bool *multiline) {
    int32_t quote = lexer->lookahead;
    advance(lexer);
    while (!lexer->eof(lexer) && lexer->lookahead != '\n') {
        int32_t c = lexer->lookahead;
        advance(lexer);
        if (c == quote) {
            return true;
        }
        if (c == '\\') {
            consume_escaped(lexer);
        } else if (c == '#' && lexer->lookahead == '{') {
            advance(lexer);
            if (!consume_interpolation(lexer, nesting + 1, multiline)) {
                return false;
            }
        }
    }
    return false;
}

// Consumes an interpolation, starting after its `#{`, through the matching `}`, and records whether
// it spans lines. False when it does not close: a `;` or a bare `{` cannot appear in an expression.
static bool consume_interpolation(TSLexer *lexer, int nesting, bool *multiline) {
    if (nesting > MAX_INTERPOLATION_NESTING) {
        return false;
    }
    int paren_depth = 0;
    int32_t previous = 0;
    while (!lexer->eof(lexer)) {
        int32_t c = lexer->lookahead;
        int32_t before = previous;
        previous = c;
        if (c == '{' || c == ';') {
            return false;
        }
        if (c == '"' || c == '\'') {
            if (!consume_nested_string(lexer, nesting, multiline)) {
                return false;
            }
            continue;
        }
        advance(lexer);
        if (c == '}') {
            return true;
        }
        if (c == '\n') {
            *multiline = true;
        } else if (c == '\\') {
            consume_escaped(lexer);
        } else if (c == '(') {
            paren_depth++;
        } else if (c == ')' && paren_depth > 0) {
            paren_depth--;
        } else if (c == '#' && lexer->lookahead == '{') {
            advance(lexer);
            if (!consume_interpolation(lexer, nesting + 1, multiline)) {
                return false;
            }
        } else if (c == '/' && lexer->lookahead == '*') {
            advance(lexer);
            int32_t last = 0;
            while (!lexer->eof(lexer) && !(last == '*' && lexer->lookahead == '/')) {
                last = lexer->lookahead;
                if (last == '\n') {
                    *multiline = true;
                }
                advance(lexer);
            }
            if (!lexer->eof(lexer)) {
                advance(lexer);
            }
        } else if (c == '/' && lexer->lookahead == '/' && (paren_depth == 0 || iswspace(before))) {
            // Inside parentheses only a `//` after whitespace is a comment, so `url(//host)` is not.
            while (!lexer->eof(lexer) && lexer->lookahead != '\n') {
                advance(lexer);
            }
        }
    }
    return false;
}

// Scans string text that holds an interpolation spanning lines. Any other string text is left to the
// internal lexer, which stops at a line break, so this succeeds only when one was crossed inside
// `#{...}`.
static bool scan_multiline_content(TSLexer *lexer, int32_t quote) {
    bool found = false;
    while (!lexer->eof(lexer) && lexer->lookahead != quote && lexer->lookahead != '\\' && lexer->lookahead != '\n') {
        int32_t c = lexer->lookahead;
        advance(lexer);
        if (c == '#' && lexer->lookahead == '{') {
            advance(lexer);
            // Where the token ends if this interpolation never closes but an earlier one spanned lines.
            lexer->mark_end(lexer);
            bool multiline = false;
            if (!consume_interpolation(lexer, 0, &multiline)) {
                return found;
            }
            found = found || multiline;
        }
    }
    lexer->mark_end(lexer);
    return found;
}

// Advances past a quoted string: the lookahead is the opening quote, and on return it is the
// character after the closing quote. A raw newline ends an unterminated string, except inside an
// interpolation. The quote ends the string even there, so an unclosed `#{` cannot carry the scan
// past it.
static void skip_string(TSLexer *lexer) {
    int32_t quote = lexer->lookahead;
    int depth = 0;
    advance(lexer);
    while (lexer->lookahead != quote && (depth > 0 || lexer->lookahead != '\n') && !lexer->eof(lexer)) {
        int32_t c = lexer->lookahead;
        advance(lexer);
        if (c == '\\') {
            consume_escaped(lexer);
        } else if (c == '#' && lexer->lookahead == '{') {
            advance(lexer);
            depth++;
        } else if (c == '}' && depth > 0) {
            depth--;
        }
    }
    if (lexer->lookahead == quote) {
        advance(lexer);
    }
}

// Whether `c` can open what follows the colon of a pseudo-class selector: the first character of
// an identifier (ASCII letter, underscore, hyphen, or any non-ASCII character), an escape, an
// interpolation, or the start of a comment that may sit between the colon and the name.
static inline bool can_follow_pseudo_class_colon(int32_t c) {
    if (c < 0x80) {
        return (c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_' || c == '-' || c == '\\' ||
               c == '#' || c == '/';
    }
    return true;
}

// Reads ahead from the character after a colon to decide whether the colon belongs to a selector:
// true when a `{` opens a block before a `;` or `}` ends the text, false otherwise. A `{` that
// opens an interpolation, and anything inside a quoted string or a comment, does not count. A `//`
// line comment is recognized only outside parentheses, so `url(http://host/path)` is not cut short.
static bool reaches_block_before_end(TSLexer *lexer) {
    bool in_block_comment = false;
    int paren_depth = 0;
    int32_t previous = 0;
    while (!lexer->eof(lexer)) {
        int32_t c = lexer->lookahead;
        if (in_block_comment) {
            advance(lexer);
            if (c == '*' && lexer->lookahead == '/') {
                advance(lexer);
                in_block_comment = false;
                previous = 0;
            }
            continue;
        }
        if (c == ';' || c == '}') {
            return false;
        }
        if (c == '{') {
            if (previous != '#') {
                return true;
            }
            advance(lexer);
            bool multiline = false;
            consume_interpolation(lexer, 0, &multiline);
            previous = '}';
            continue;
        }
        if (c == '"' || c == '\'') {
            skip_string(lexer);
            previous = c;
            continue;
        }
        if (c == '\\') {
            advance(lexer);
            if (!lexer->eof(lexer)) {
                advance(lexer);
            }
            previous = 0;
            continue;
        }
        if (c == '/') {
            advance(lexer);
            if (lexer->lookahead == '*') {
                advance(lexer);
                in_block_comment = true;
            } else if (lexer->lookahead == '/' && paren_depth == 0) {
                while (lexer->lookahead != '\n' && !lexer->eof(lexer)) {
                    advance(lexer);
                }
            }
            previous = 0;
            continue;
        }
        if (c == '(') {
            paren_depth++;
        } else if (c == ')' && paren_depth > 0) {
            paren_depth--;
        }
        previous = c;
        advance(lexer);
    }
    return false;
}

// Scans a bare-word map key: identifier characters followed, after optional whitespace, by a single
// colon. The token ends before the colon. The base grammar's plain value token would otherwise
// swallow the colon (`key:` is a valid plain value), so the key has to be recognized here.
static bool scan_map_key(TSLexer *lexer) {
    while (iswspace(lexer->lookahead)) {
        skip(lexer);
    }
    if (!((is_name_char(lexer->lookahead) && !iswdigit(lexer->lookahead)) || lexer->lookahead == '\\')) {
        return false;
    }
    while (is_name_char(lexer->lookahead) || lexer->lookahead == '\\') {
        if (lexer->lookahead != '\\') {
            advance(lexer);
        } else if (!consume_name_escape(lexer)) {
            return false;
        }
    }
    lexer->mark_end(lexer);
    while (iswspace(lexer->lookahead)) {
        advance(lexer);
    }
    if (lexer->lookahead != ':') {
        return false;
    }
    advance(lexer);
    if (lexer->lookahead == ':') {
        return false;
    }
    lexer->result_symbol = MAP_KEY;
    return true;
}

// Whether the lookahead starts the next item of a space-separated list, as `b` does in `(a b)`.
// An operator character does not, so `($a -1)`, `(1 +2)`, and `($w /$h)` stay arithmetic as they
// do without the list, and neither does a `.` that does not start a number (`(a...)`), a
// separator, or a closing parenthesis. A word that is exactly `and` or `or` is an operator too.
static bool starts_list_item(TSLexer *lexer) {
    int32_t c = lexer->lookahead;
    if (c == '.') {
        advance(lexer);
        return iswdigit(lexer->lookahead);
    }
    if (c == '$' || c == '#' || c == '"' || c == '\'' || c == '(' || c == '&' || c == '\\' ||
        iswdigit(c)) {
        return true;
    }
    if (!((c >= 'a' && c <= 'z') || (c >= 'A' && c <= 'Z') || c == '_' || c >= 0x80)) {
        return false;
    }
    char word[4];
    unsigned length = 0;
    while (is_name_char(lexer->lookahead) && length < 3) {
        word[length++] = (char)lexer->lookahead;
        advance(lexer);
    }
    if (is_name_char(lexer->lookahead)) {
        return true;
    }
    word[length] = '\0';
    return strcmp(word, "and") != 0 && strcmp(word, "or") != 0;
}

bool tree_sitter_scss_external_scanner_scan(void *payload, TSLexer *lexer, const bool *valid_symbols) {
    (void)payload;
    if (valid_symbols[ERROR_RECOVERY]) {
        return false;
    }

    // Tried before anything that skips whitespace, which is part of a string's text.
    if (valid_symbols[SINGLE_QUOTED_MULTILINE_CONTENT]) {
        lexer->result_symbol = SINGLE_QUOTED_MULTILINE_CONTENT;
        return scan_multiline_content(lexer, '\'');
    }
    if (valid_symbols[DOUBLE_QUOTED_MULTILINE_CONTENT]) {
        lexer->result_symbol = DOUBLE_QUOTED_MULTILINE_CONTENT;
        return scan_multiline_content(lexer, '"');
    }

    if (valid_symbols[CONCAT]) {
        if (is_name_char(lexer->lookahead) || lexer->lookahead == '#') {
            lexer->result_symbol = CONCAT;
            if (lexer->lookahead == '#') {
                lexer->mark_end(lexer);
                advance(lexer);
                return lexer->lookahead == '{';
            }
            return true;
        }
        if (lexer->lookahead == '\\') {
            lexer->result_symbol = CONCAT;
            lexer->mark_end(lexer);
            return consume_name_escape(lexer);
        }
    }

    // The list separator is the whitespace itself, so the token is empty and starts after it. It is
    // not tried where another token that reads past whitespace is also valid.
    if (valid_symbols[LIST_SPACE] && iswspace(lexer->lookahead) && !valid_symbols[DESCENDANT_OP] &&
        !valid_symbols[PSEUDO_CLASS_SELECTOR_COLON] && !valid_symbols[MAP_KEY]) {
        while (iswspace(lexer->lookahead)) {
            skip(lexer);
        }
        lexer->mark_end(lexer);
        lexer->result_symbol = LIST_SPACE;
        return starts_list_item(lexer);
    }

    if (iswspace(lexer->lookahead) && valid_symbols[DESCENDANT_OP]) {
        lexer->result_symbol = DESCENDANT_OP;

        skip(lexer);
        while (iswspace(lexer->lookahead)) {
            skip(lexer);
        }
        lexer->mark_end(lexer);

        if (lexer->lookahead == '#' || lexer->lookahead == '.' || lexer->lookahead == '[' || lexer->lookahead == '-' ||
            lexer->lookahead == '*' || lexer->lookahead == '&' || is_name_char(lexer->lookahead)) {
            return true;
        }
        // An escape starts a type selector. The token already ends before the backslash.
        if (lexer->lookahead == '\\') {
            return consume_name_escape(lexer);
        }

        if (lexer->lookahead == ':') {
            advance(lexer);
            // A second colon starts a pseudo-element (`.a ::before`), which is also a selector.
            if (iswspace(lexer->lookahead) ||
                (lexer->lookahead != ':' && !can_follow_pseudo_class_colon(lexer->lookahead))) {
                return false;
            }
            return reaches_block_before_end(lexer);
        }
    }

    if (valid_symbols[PSEUDO_CLASS_SELECTOR_COLON]) {
        while (iswspace(lexer->lookahead)) {
            skip(lexer);
        }
        if (lexer->lookahead == ':') {
            advance(lexer);
            if (lexer->lookahead == ':') {
                return false;
            }
            // Whitespace after the colon means a declaration: `font: { family: x; }` is a nested
            // property block, not a pseudo class selector. So does a first character that cannot
            // start a class name, such as a digit, `$`, `(` or a quote: `margin: 0 auto;` and
            // `content:"{"` are declarations whatever follows.
            if (iswspace(lexer->lookahead) || !can_follow_pseudo_class_colon(lexer->lookahead)) {
                return false;
            }
            lexer->mark_end(lexer);
            // A `{` that opens a block makes this a pseudo class selector, a `;` indicates a
            // property.
            if (reaches_block_before_end(lexer)) {
                lexer->result_symbol = PSEUDO_CLASS_SELECTOR_COLON;
                return true;
            }
            return false;
        }
    }

    if (valid_symbols[MAP_KEY]) {
        return scan_map_key(lexer);
    }

    return false;
}
