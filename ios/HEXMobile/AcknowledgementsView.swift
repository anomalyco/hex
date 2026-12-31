import SwiftUI

/// Settings › Acknowledgements: the data Hex ships, with the notices its licences ask for.
struct AcknowledgementsView: View {
    @Environment(\.dismiss) private var dismiss

    var body: some View {
        NavigationStack {
            ScrollView {
                VStack(alignment: .leading, spacing: 20) {
                    ForEach(Self.shown, id: \.title) { entry in
                        VStack(alignment: .leading, spacing: 6) {
                            Text(entry.title)
                                .font(.body.weight(.medium))
                                .foregroundStyle(HexTheme.textBase)
                            Text(entry.body)
                                .font(.subheadline)
                                .foregroundStyle(HexTheme.textMuted)
                                .textSelection(.enabled)
                        }
                    }
                }
                .padding(.horizontal, HexTheme.pageMargin)
                .padding(.vertical, 20)
                .frame(maxWidth: .infinity, alignment: .leading)
            }
            .background(HexTheme.bgBase)
            .navigationTitle("Acknowledgements")
            .navigationBarTitleDisplayMode(.inline)
            .toolbar {
                ToolbarItem(placement: .confirmationAction) {
                    Button("Done") { dismiss() }
                }
            }
        }
    }

    struct Entry {
        let title: String
        let body: String
    }

    /// Spatial autocorrect's word lists (`scripts/build-typing-model.py`), the keyboard's
    /// never-suggest list (`OffensiveWords`), the speech models Hex downloads (Parakeet V2,
    /// and Parakeet Ultra for Settings › Dictation › Model: Multilingual), and what Labs › Smart
    /// context autocorrect's typing model was trained on; keep in step with ios/README.md.
    static let entries: [Entry] = [
        Entry(
            title: "Google Books Ngram data",
            body: """
            English, Spanish, German, French and Italian keyboard word and word-pair frequencies \
            (.hextm), English, German, French and Italian capitalization shares (.names/.capitals), and French and \
            Italian validity lists (.valid) come from Google Books Ngram Viewer, version 3 \
            (2020-02-17), by Google and the Google Books Ngram contributors \
            (https://storage.googleapis.com/books/ngrams/books/datasetsv3.html), licensed under \
            Creative Commons Attribution 3.0 Unported \
            (https://creativecommons.org/licenses/by/3.0/). Hex lowercases and sums counts for \
            1980–2019, filters spellings, selects informative pairs and quantizes probabilities. \
            French and Italian validity lists retain words outside the model used at least 3,000 \
            times; capitalization lists store each word's share of capitalized uses. German, French \
            and Italian use corpus spellings, retaining French and Italian elisions. English and \
            Spanish use the spelling lists below.
            """
        ),
        Entry(
            title: "SCOWL",
            body: """
            English words are checked against SCOWL (Spell Checker Oriented Word Lists) and \
            VarCon by Kevin Atkinson, sizes up to 70 (wordlist.aspell.net).

            Copyright 2000-2018 by Kevin Atkinson

            Permission to use, copy, modify, distribute and sell these word lists, the \
            associated scripts, the output created from the scripts, and its documentation \
            for any purpose is hereby granted without fee, provided that the above copyright \
            notice appears in all copies and that both that copyright notice and this \
            permission notice appear in supporting documentation. Kevin Atkinson makes no \
            representations about the suitability of this array for any purpose. It is \
            provided "as is" without express or implied warranty.

            SCOWL's inflections come from WordNet 1.6, Copyright 1997 by Princeton \
            University. All rights reserved. THIS SOFTWARE AND DATABASE IS PROVIDED "AS IS" \
            AND PRINCETON UNIVERSITY MAKES NO REPRESENTATIONS OR WARRANTIES, EXPRESS OR \
            IMPLIED. BY WAY OF EXAMPLE, BUT NOT LIMITATION, PRINCETON UNIVERSITY MAKES NO \
            REPRESENTATIONS OR WARRANTIES OF MERCHANTABILITY OR FITNESS FOR ANY PARTICULAR \
            PURPOSE OR THAT THE USE OF THE LICENSED SOFTWARE, DATABASE OR DOCUMENTATION WILL \
            NOT INFRINGE ANY THIRD PARTY PATENTS, COPYRIGHTS, TRADEMARKS OR OTHER RIGHTS. The \
            name of Princeton University or Princeton may not be used in advertising or \
            publicity pertaining to distribution of the software and/or database.

            Its other sources (12Dicts, Moby Words II, and Brian Kelk's UK English Wordlist) \
            are in the public domain.
            """
        ),
        Entry(
            title: "Leipzig Corpora Collection",
            body: """
            English words newer than the books and their spellings ("ChatGPT", "TikTok") come \
            from the Leipzig Corpora Collection's English news downloads for 2023, 2024 and \
            2025, Leipzig University and the Saxon Academy of Sciences and Humanities in \
            Leipzig (D. Goldhahn, T. Eckart and U. Quasthoff, LREC 2012; \
            wortschatz-leipzig.de/en/download), licensed under Creative Commons Attribution \
            4.0 (creativecommons.org/licenses/by/4.0). Hex keeps only word counts, how many \
            sites use each word and its spellings.
            """
        ),
        Entry(
            title: "Norwegian Bokmål word data",
            body: """
            Norwegian Bokmål keyboard language model: N-grammer fra Nasjonalbiblioteket 2026, \
            National Library of Norway (Nasjonalbiblioteket). Book unigrams and bigrams ("digibok"), \
            language nob, 1980–2019. CC0 1.0 Universal: https://creativecommons.org/publicdomain/zero/1.0/ \
            https://data.norge.no/nb/datasets/f2eebe8b-bd83-34e4-bcf3-c0c5e37a77f8/n-grammer-fra-nasjonalbiblioteket-2026 \
            Spelling filter: Norsk ordbank – bokmål 2005, 1 February 2022, University of Bergen \
            (Universitetet i Bergen) and the Language Council of Norway (Språkrådet), distributed by \
            Nasjonalbiblioteket. CC BY 4.0: https://creativecommons.org/licenses/by/4.0/ \
            https://data.norge.no/en/datasets/f0db926d-a154-3a12-82b8-6573b57f6dbb/norsk-ordbank-norwegian-bokmal-2005 \
            Changes: normalized and lowercased word forms, filtered the book counts to attested \
            Bokmål spellings, selected informative pairs and quantized probabilities into HXTM v3. \
            The Bokmål validity list (nb.valid) is the Norsk ordbank \
            standard full forms outside the model \
            that the same book counts use at least 1,000 times, with each word's count quantized to a cost.
            """
        ),
        Entry(
            title: "Portuguese word data",
            body: """
            Portuguese (Brazil) keyboard language model (pt.hextm), capitalization list (pt.capitals) and \
            validity list (pt.valid): word and word-pair counts from the \
            Leipzig Corpora Collection's \
            downloadable Portuguese corpora (por-br_newscrawl_2011, por_news_2019 to 2024, por_newscrawl_2011 \
            to 2020, por-pt_newscrawl_2011 and por-pt_web_2014 and 2015, 1M sentences each), Leipzig University \
            and the Saxon Academy of Sciences and Humanities in Leipzig: D. Goldhahn, T. Eckart and \
            U. Quasthoff, Building Large Monolingual Dictionaries at the Leipzig Corpora Collection: From 100 \
            to 200 Languages, LREC 2012. https://wortschatz-leipzig.de/en/download \
            And from ParlaIbero-BR: Parliamentary Speeches from Brazil (2003-2025) and ParlaIbero-PT: \
            Parliamentary Speeches from Portugal (1976-2025), version 2, by Rodrigo Rodrigues-Silveira, \
            University of Salamanca, Harvard Dataverse. https://doi.org/10.7910/DVN/VTXNW3 and \
            https://doi.org/10.7910/DVN/VRPUFU \
            Both under Creative Commons Attribution 4.0 International: \
            https://creativecommons.org/licenses/by/4.0/ \
            Changes: gave each news sentence to Brazil or Portugal by the site it came from, lowercased and \
            counted words (Brazil's speeches from 2009, Portugal's from 1995, each news use counted ten times a \
            speech's) and word pairs (news only), left out spellings the 1990 spelling agreement retired and \
            plain spellings of a much commoner accented word, selected informative pairs and quantized \
            probabilities into HXTM v3. The capitalization list is the share of \
            each word the Brazilian counts write with a capital first letter. The validity list holds Brazil's \
            spellings outside the model and Portugal's own spellings from the Portuguese counts, each word's \
            count quantized to a cost. Hex's own chat words (such as vc, pra and tá) were written for Hex.
            """
        ),
        Entry(
            title: "English key calibration",
            body: """
            English key calibration (en.hxkg) is fitted from the training splits of \
            futo-org/swipe.futo.org (https://huggingface.co/datasets/futo-org/swipe.futo.org) and \
            Leiva et al., How-We-Swipe Shape-writing Dataset (MobileHCI 2021; \
            https://osf.io/sj67f/). Hex converts touch coordinates, fits per-key Gaussian \
            distributions and quantizes them into HXKG v1; no individual traces are bundled.

            MIT License

            Copyright (c) 2025 FUTO \
            Copyright (c) 2021 L. A. Leiva, S. Kim, W. Cui, X. Bi, A. Oulasvirta

            Permission is hereby granted, free of charge, to any person obtaining a copy \
            of this software and associated documentation files (the "Software"), to deal \
            in the Software without restriction, including without limitation the rights \
            to use, copy, modify, merge, publish, distribute, sublicense, and/or sell \
            copies of the Software, and to permit persons to whom the Software is \
            furnished to do so, subject to the following conditions:

            The above copyright notice and this permission notice shall be included in all \
            copies or substantial portions of the Software.

            THE SOFTWARE IS PROVIDED "AS IS", WITHOUT WARRANTY OF ANY KIND, EXPRESS OR \
            IMPLIED, INCLUDING BUT NOT LIMITED TO THE WARRANTIES OF MERCHANTABILITY, \
            FITNESS FOR A PARTICULAR PURPOSE AND NONINFRINGEMENT. IN NO EVENT SHALL THE \
            AUTHORS OR COPYRIGHT HOLDERS BE LIABLE FOR ANY CLAIM, DAMAGES OR OTHER \
            LIABILITY, WHETHER IN AN ACTION OF CONTRACT, TORT OR OTHERWISE, ARISING FROM, \
            OUT OF OR IN CONNECTION WITH THE SOFTWARE OR THE USE OR OTHER DEALINGS IN THE \
            SOFTWARE.
            """
        ),
        Entry(
            title: "List of Dirty, Naughty, Obscene, and Otherwise Bad Words",
            body: """
            The keyboard's suggestion filter uses the List of Dirty, Naughty, Obscene, and \
            Otherwise Bad Words (LDNOOBW), © 2012–2020 Shutterstock, Inc., and contributors: \
            its English, Spanish, German, Norwegian, French, Italian and Portuguese lists, revision 5faf2ba \
            (github.com/LDNOOBW/List-of-Dirty-Naughty-Obscene-and-Otherwise-Bad-Words), \
            licensed under Creative Commons Attribution 4.0 International \
            (creativecommons.org/licenses/by/4.0). Hex lowercased and classified the entries, \
            omitted ordinary, medical and search-only terms, and added common slurs, \
            inflections and spelling variants.
            """
        ),
        Entry(
            title: "Parakeet V2",
            body: """
            Hex dictates English with NVIDIA's Parakeet TDT 0.6B v2 \
            (huggingface.co/nvidia/parakeet-tdt-0.6b-v2), licensed under Creative Commons \
            Attribution 4.0 International (creativecommons.org/licenses/by/4.0), downloaded as \
            FluidInference's Core ML conversion (huggingface.co/FluidInference/\
            parakeet-tdt-0.6b-v2-coreml, CC BY 4.0), which stores the encoder's weights at \
            reduced precision; Hex uses its files unchanged.
            """
        ),
        Entry(
            title: "Parakeet Ultra",
            body: """
            Settings › Dictation › Model: Multilingual downloads Parakeet Ultra by Moondream \
            (huggingface.co/moondream/parakeet-ultra), a post-training of NVIDIA's Parakeet \
            TDT 0.6B v3 (huggingface.co/nvidia/parakeet-tdt-0.6b-v3), both licensed under \
            Creative Commons Attribution 4.0 International \
            (creativecommons.org/licenses/by/4.0). Core ML conversion by FluidInference \
            (huggingface.co/FluidInference/parakeet-ultra-coreml, CC BY 4.0), which \
            stores the encoder's weights as 8-bit integers and re-exports the decoder and \
            joint; Hex uses its files unchanged.
            """
        ),
        Entry(
            title: "Speaker labels",
            body: """
            Settings › Labs › Meetings can download pyannote's Community-1 speaker diarization \
            pipeline (huggingface.co/pyannote/speaker-diarization-community-1), licensed under \
            Creative Commons Attribution 4.0 International \
            (creativecommons.org/licenses/by/4.0), with speaker embeddings from WeSpeaker and \
            PLDA parameters by Brno University of Technology / BUT Speech@FIT (CC BY 4.0). \
            Modified Core ML conversion by FluidInference (huggingface.co/FluidInference/\
            speaker-diarization-coreml, CC BY 4.0: fixed and enumerated shapes, mixed precision, \
            and separated FBank); Hex uses those converted files unchanged.
            """
        ),
        Entry(
            title: "FluidAudio and fastcluster",
            body: """
            On-device Parakeet speech recognition and Meetings' speaker labels run through \
            FluidAudio by FluidInference (github.com/FluidInference/FluidAudio), licensed under the \
            Apache License, Version 2.0 (apache.org/licenses/LICENSE-2.0), built with its TTS, G2P \
            and text-processing traits disabled. FluidAudio compiles FastClusterWrapper, derived from fastcluster:

            Copyright: until package version 1.1.23 © 2011 Daniel Müllner (danifold.net); all \
            changes from version 1.1.24 on © Google Inc. (google.com). All rights reserved.

            Redistribution and use in source and binary forms, with or without modification, are \
            permitted provided that the following conditions are met: (1) redistributions of source \
            code must retain the above copyright notice, this list of conditions and the following \
            disclaimer; (2) redistributions in binary form must reproduce the above copyright \
            notice, this list of conditions and the following disclaimer in the documentation \
            and/or other materials provided with the distribution. THIS SOFTWARE IS PROVIDED BY THE \
            COPYRIGHT HOLDERS AND CONTRIBUTORS "AS IS" AND ANY EXPRESS OR IMPLIED WARRANTIES, \
            INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF MERCHANTABILITY AND FITNESS \
            FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT SHALL THE COPYRIGHT HOLDER OR \
            CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, INCIDENTAL, SPECIAL, EXEMPLARY, OR \
            CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS \
            OR SERVICES; LOSS OF USE, DATA, OR PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED \
            AND ON ANY THEORY OF LIABILITY, WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT \
            (INCLUDING NEGLIGENCE OR OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, \
            EVEN IF ADVISED OF THE POSSIBILITY OF SUCH DAMAGE.
            """
        ),
        Entry(
            title: "FineWeb, OpenAssistant and Aya",
            body: """
            Settings › Labs › Smart context autocorrect downloads a typing model that Hex trained \
            from scratch on text from FineWeb, FineWeb-Edu and FineWeb-2 by Hugging Face \
            (huggingface.co/datasets/HuggingFaceFW/fineweb, fineweb-edu and fineweb-2), made \
            available under the Open Data Commons Attribution License v1.0 \
            (opendatacommons.org/licenses/by/1-0), and on the human-written messages of \
            OpenAssistant's oasst1 and oasst2 (huggingface.co/datasets/OpenAssistant/oasst1 and \
            oasst2) and of the Aya Dataset by Cohere Labs \
            (huggingface.co/datasets/CohereLabs/aya_dataset), licensed under the Apache License, \
            Version 2.0 (apache.org/licenses/LICENSE-2.0). Hex cleaned and sampled the text; the \
            model holds what it learned from it, not the text itself.
            """
        ),
        Entry(
            title: "RLA-ES",
            body: """
            Spanish words are checked against RLA-ES, the Spanish spelling dictionaries for \
            LibreOffice by Santiago Bosio and contributors (Spain and Mexico), used under the \
            Mozilla Public License 1.1 (github.com/sbosio/rla-es).
            """
        ),
    ]

    /// The entries the app shows: Polish's once the keyboard bundles its model (`pl.hextm`).
    static var shown: [Entry] {
        entries + (keyboardBundles("pl.hextm") ? polishEntries : [])
    }

    private static func keyboardBundles(_ file: String) -> Bool {
        guard let plugins = Bundle.main.builtInPlugInsURL else { return false }
        let path = plugins.appendingPathComponent("HEXKeyboard.appex").appendingPathComponent(file).path
        return FileManager.default.fileExists(atPath: path)
    }

    /// Polish's typing model (`scripts/build-typing-model.py pl`, its inputs in
    /// `POLISH_INPUTS`); keep in step with ios/README.md.
    static let polishEntries: [Entry] = [
        Entry(
            title: "National Corpus of Polish n-grams",
            body: """
            Polish word and word-pair frequencies come from the n-grams of the National Corpus \
            of Polish's balanced subcorpus (NKJP; Institute of Computer Science, Polish Academy \
            of Sciences; zil.ipipan.waw.pl/NKJPNGrams), made available by its authors under a \
            Creative Commons Attribution licence (creativecommons.org/licenses/by/; the page \
            names no version). Hex keeps the words PoliMorf \
            lists, leaves out spellings typed without their marks, and stores the frequencies \
            rounded.
            """
        ),
        Entry(
            title: "ParlaMint",
            body: """
            Which Polish spellings are missing their marks, and which words are names, is checked \
            against the Polish part of \
            ParlaMint 5.0, the Sejm and Senate transcripts 2015-2022 (Erjavec et al., \
            Multilingual comparable corpora of parliamentary debates ParlaMint 5.0, CLARIN.SI, \
            hdl.handle.net/11356/2004), licensed under Creative Commons Attribution 4.0 \
            International (creativecommons.org/licenses/by/4.0).
            """
        ),
        Entry(
            title: "PoliMorf",
            body: """
            Polish words are checked against PoliMorf (2018-07-23; Woliński, Miłkowski, \
            Ogrodniczuk, Przepiórkowski, Szałkiewicz; hdl.handle.net/11321/577).

            Portions copyright © 2011 Marek Futrega, Piotr Gackiewicz, Mirosław Prywata, \
            Włodzimierz Macewicz, Marcin Miłkowski
            Portions copyright © 2007–2018 Zygmunt Saloni, Włodzimierz Gruszczyński, \
            Marcin Woliński, Robert Wołosz, Danuta Skowrońska
            Portions copyright © 2011–2018 Institute of Computer Science, Polish Academy of Sciences

            All rights reserved.

            Redistribution and use in source and binary forms, with or without modification, \
            are permitted provided that the following conditions are met:

            Redistributions of source code must retain the above copyright notice, this list \
            of conditions and the following disclaimer.
            Redistributions in binary form must reproduce the above copyright notice, this \
            list of conditions and the following disclaimer in the documentation and/or other \
            materials provided with the distribution.

            THIS SOFTWARE IS PROVIDED BY COPYRIGHT HOLDERS “AS IS” AND ANY EXPRESS OR IMPLIED \
            WARRANTIES, INCLUDING, BUT NOT LIMITED TO, THE IMPLIED WARRANTIES OF \
            MERCHANTABILITY AND FITNESS FOR A PARTICULAR PURPOSE ARE DISCLAIMED. IN NO EVENT \
            SHALL COPYRIGHT HOLDERS OR CONTRIBUTORS BE LIABLE FOR ANY DIRECT, INDIRECT, \
            INCIDENTAL, SPECIAL, EXEMPLARY, OR CONSEQUENTIAL DAMAGES (INCLUDING, BUT NOT \
            LIMITED TO, PROCUREMENT OF SUBSTITUTE GOODS OR SERVICES; LOSS OF USE, DATA, OR \
            PROFITS; OR BUSINESS INTERRUPTION) HOWEVER CAUSED AND ON ANY THEORY OF LIABILITY, \
            WHETHER IN CONTRACT, STRICT LIABILITY, OR TORT (INCLUDING NEGLIGENCE OR \
            OTHERWISE) ARISING IN ANY WAY OUT OF THE USE OF THIS SOFTWARE, EVEN IF ADVISED OF \
            THE POSSIBILITY OF SUCH DAMAGE.
            """
        ),
    ]
}
