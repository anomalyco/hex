#if DEBUG
import Foundation

/// What was said at the made-up meeting the scenes show. Nobody in it exists.
@MainActor
enum MeetingsFixtureScript {
    /// Seconds a letter takes.
    private static let pace = 0.071

    /// Who, how long nobody spoke before, and what they said.
    private static let lines: [(voice: String, after: Double, text: String)] = [
        ("b", 0.4, "Okay, I think that's everyone. Two things today: the onboarding copy, and whether we ship on Thursday."),
        ("a", 0.9, "I rewrote the first screen last night. It's down to one sentence and a button."),
        ("b", 0.8, "Good. Does it still say what happens to your data?"),
        ("a", 0.6, "It does, on the second screen. Right where people start to wonder about it."),
        ("c", 1.1, "That tested well. Four out of five people read it this time, and nobody asked where the recordings go."),
        ("b", 0.7, "What did the fifth one do?"),
        ("c", 0.5, "Went straight past it, opened Settings, and found the same sentence there, so I'd call that a pass too. The one thing I'd change is the button. It says Continue, and two people waited for something else to happen before they pressed it."),
        ("a", 0.8, "We could say what comes next. Choose a language, or Allow microphone. Then nobody has to guess what they're agreeing to."),
        ("b", 0.6, "I like that. It's also one less thing to translate twice."),
        ("c", 0.7, "It's longer in German. I'll check that it fits on the small phone before we promise anything."),
        ("b", 2.8, "What about the picture on the first screen? Last week we said it looked like an ad for a different app."),
        ("a", 0.9, "It's gone. There's just the sentence, and the waveform moving behind it. When you talk, it answers. You understand the whole thing before you've read a word, and it's the real one, so there's nothing to keep up to date."),
        ("b", 0.6, "Can I see it?"),
        ("a", 4.2, "Here. Say something."),
        ("b", 1.4, "Hello. Oh, that's nice. That's much better than the picture."),
        ("a", 0.8, "The people I tested it with all did the same thing. They said hello to it, and then they laughed. I didn't have to explain a single screen after that."),
        ("b", 0.9, "Then let's keep it. Is anything about it slow on an older phone?"),
        ("a", 0.7, "I tried it on the oldest one we support. It drops a frame when the keyboard comes up and it's smooth again after that. I wouldn't hold anything for it."),
        ("a", 5.6, "One more on the copy. The last screen says you're all set. I'd rather it said what to do first, because that's where we lose people. They finish, they see an empty screen, and they close it."),
        ("b", 0.8, "What would it say?"),
        ("a", 0.6, "Record something. Anything. There's one button, and it's already under your thumb."),
        ("b", 0.7, "Fine by me. Write it up and I'll read it this afternoon."),
        ("b", 3.4, "Okay, Thursday. What's left?"),
        ("c", 0.9, "Just the export bug. Long titles get cut off in the shared file. I have a fix, and it needs a second pair of eyes."),
        ("a", 0.6, "Send it over, I'll look after lunch."),
        ("c", 0.8, "It's a small change, but it touches the file names, and those are what people search for later. I want somebody to try the strange ones. Titles with a slash in them, or an emoji, or nothing at all."),
        ("a", 0.7, "I have a list of those from the last time this broke. I'll run all of them, and I'll add the ones people sent in since."),
        ("b", 0.9, "Great. If that lands today, we ship on Thursday. If it doesn't, we say so tomorrow morning and move to Monday. I don't want anybody finishing this at midnight."),
        ("c", 0.6, "Works for me."),
        ("b", 6.1, "Is there anything we'd be embarrassed about on Thursday? Leave the bugs out of it. I mean something we know isn't as good as it should be."),
        ("a", 1.8, "The search. It finds things, but it doesn't show you where. You type a word, you get a meeting, and then you read the whole meeting to find the word."),
        ("c", 0.7, "That one bothers me too. It's two days, maybe less. We have the times for every word already, we just don't use them."),
        ("b", 1.2, "Two days we don't have before Thursday."),
        ("a", 0.6, "No. But it could be the first thing after. I'd rather ship without it and say what's coming than rush it in and have it be wrong."),
        ("b", 0.8, "Agreed. Put it at the top of the next list, and let's write the release notes as if somebody will read them this time."),
        ("c", 3.9, "Who's around on Thursday? I'm on a train until ten."),
        ("a", 0.6, "I'm here all day. I can press the button."),
        ("b", 0.7, "Then it's you. I'll watch the messages in the morning, and we talk at four, whatever happens. If something looks off, we stop it first and find out why second."),
        ("c", 0.9, "I'll have the dashboard open from the train. If the line for failed exports moves at all, I'll call you both."),
        ("b", 1.1, "Perfect. Ines wanted to say something about the support page, but she's out today, so we'll take that one tomorrow. Anything else?"),
        ("a", 1.6, "Only that I think this is the first one I'd give to my parents without standing next to them."),
        ("c", 0.6, "Put that in the release notes."),
        ("b", 0.8, "Okay. Go and fix the export. Thank you, both."),
    ]

    private static let spoken: [(voice: String, start: Double, end: Double, text: String)] = {
        var clock = 0.0
        return lines.map { line in
            let start = clock + line.after
            clock = start + Double(line.text.count) * pace
            return (line.voice, start, clock, line.text)
        }
    }()

    /// The recording runs on for a moment after the last word.
    static let seconds = (spoken.last?.end ?? 0) + 14

    static let words: [MeetingWord] = spoken.flatMap { line in
        MeetingWordTiming.spread(line.text, over: Int64(line.start * 1000) ... Int64(line.end * 1000))
    }

    static let turns: [MeetingVoiceTurn] = spoken.map { line in
        MeetingVoiceTurn(voice: line.voice, startMS: Int64(line.start * 1000) - 80, endMS: Int64(line.end * 1000) + 120)
    }

    /// Not everybody sits as close to the iPhone, and between turns nobody speaks.
    static func presence(_ time: Double) -> Double {
        guard let line = spoken.last(where: { $0.start <= time }), time < line.end else { return 0.03 }
        return ["a": 1, "b": 0.78, "c": 0.56][line.voice] ?? 1
    }

    /// How loud the room is at a moment, 0...1: words in phrases, and breaths between them.
    nonisolated static func loudness(_ time: Double) -> Double {
        func noise(_ at: Double, _ seed: Double) -> Double {
            func value(_ step: Double) -> Double {
                let wave = sin(step * 127.1 + seed * 311.7) * 43_758.5453
                return wave - wave.rounded(.down)
            }
            let low = at.rounded(.down)
            let part = at - low
            return value(low) + (value(low + 1) - value(low)) * part * part * (3 - 2 * part)
        }
        let phrase = min(1, max(0, (noise(time * 0.7, 1) - 0.13) * 6))
        let syllable = pow(abs(sin(.pi * (2.15 * time + 0.55 * noise(time * 1.7, 2)))), 0.8)
        let stress = 0.42 + 0.58 * noise(time * 2.3, 3)
        return phrase * (0.18 + 0.82 * syllable) * stress
    }
}
#endif