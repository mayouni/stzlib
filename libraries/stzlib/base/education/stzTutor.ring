#--------------------------------------------------------------#
#        SOFTANZA LIBRARY (V0.9) - STZTUTOR                    #
#   An accelerative library for Ring applications, and more!   #
#--------------------------------------------------------------#
#                                                              #
#   Description  : The TUTOR asks, and never cheats. It is     #
#                  wise coding pointed at the gap between the  #
#                  learner's attempt and what the exercise     #
#                  needs, under Zai-Jr's three rules.          #
#   Version      : V0.9 (2026)                                 #
#   Author       : Mansour Ayouni (kalidianow@gmail.com)       #
#                                                              #
#--------------------------------------------------------------#
#
# THE THREE RULES (charter 5.5, adopted from Zin's Zai-Jr design):
#   1. it never writes the learner's code before the exercise is passed;
#   2. it never explains ahead of where the learner is (a spoiler);
#   3. it never answers before the learner has tried.
#
# BY CONSTRUCTION, not by vigilance: every reply is built from the
# templates below, and no template carries code. A last filter removes
# any word a right answer calls (ForbiddenWords) should one ever slip
# into a reply -- and FilteredCount() lets a guard prove it never had to.
#
# THE GAP IS WISE CODING'S, not a keyword guess: the learner's attempt
# becomes facts in a small knowledge space (the attempt ASKS, FINDS,
# APPLIES), the exercise's needed steps become a stzGoal, and the
# conversation's own AskInXT names the first missing step. The tutor
# only chooses the words to say it in the learner's language.
#
# RULE 2 IS A QUESTION OF POSITION. With a course laid on (WithCourse),
# the tutor knows WHERE the learner is -- the first chapter with an
# exercise not yet passed -- and WHAT each chapter teaches, read from
# the names its own cells call and from its title in the learner's
# language. A question about a chapter AHEAD is not explained: the
# tutor names the chapter and asks about the current step. A question
# about a chapter BEHIND is recalled in that chapter's own recap words.
# Only the current chapter gets the gap conversation. Without a course
# the tutor knows one exercise, and rule 2 cannot bite (tutor_narrated
# proves both faces).
#
# No language model is involved, and none is needed (law 6).

func StzTutorQ(poExercise, pcLearnerFolder, pcLang)
	return new stzTutor(poExercise, pcLearnerFolder, pcLang)

func _EduHasAnyWord(pcText, pacWords)
	_c_ = StzLower(pcText)
	_nL_ = len(pacWords)
	for _i_ = 1 to _nL_
		if StzFindFirst(StzLower(pacWords[_i_]), _c_) > 0
			return 1
		ok
	next
	return 0

# A word as the tutor compares it: lowercased, and without the Arabic
# writing marks (tashkeel, tatweel) the natural pack also deletes before
# matching -- a learner types them freely or not at all.
func _EduBareWord(pcWord)
	_c_ = StzLower(pcWord)
	_acMarks_ = [ StzChar(1600), StzChar(1611), StzChar(1612), StzChar(1613), StzChar(1614),
		StzChar(1615), StzChar(1616), StzChar(1617), StzChar(1618) ]
	for _i_ = 1 to 9
		_c_ = StzReplace(_c_, _acMarks_[_i_], "")
	next
	return _c_

# The bare words of a text, punctuation removed (Latin and Arabic).
func _EduWordsOf(pcText)
	_c_ = pcText
	_acP_ = [ ",", ".", "?", "!", ";", ":", "(", ")", "[", "]", "'", '"', "«", "»", "،", "؟", "؛",
		char(10), char(13), char(9) ]
	_nP_ = len(_acP_)
	for _i_ = 1 to _nP_
		_c_ = StzReplace(_c_, _acP_[_i_], " ")
	next
	_acRaw_ = StzSplit(_c_, " ")
	_acRes_ = []
	_nL_ = len(_acRaw_)
	for _i_ = 1 to _nL_
		_w_ = _EduBareWord(ring_trim(_acRaw_[_i_]))
		if _w_ != ""
			_acRes_ + _w_
		ok
	next
	return _acRes_

# A word edge: nothing, a space, or a punctuation mark of either script.
func _EduIsWordEdge(pcChar)
	if pcChar = "" or pcChar = " "
		return 1
	ok
	return StzFindFirst(pcChar, [ ",", ".", "?", "!", ";", ":", "(", ")", "[", "]", "'", '"', "«", "»",
		"،", "؟", "؛", "-", "/", char(10), char(13), char(9) ]) > 0

# WHICH CHAPTER A QUESTION IS ABOUT, BY TITLE WORDS ALONE. A word may
# reach a chapter only if it DISTINGUISHES that chapter: it is a content
# word of this title and of no other title of the course, and each word
# counts once however often its title repeats it. Two such words are
# needed, or the only one when the title has only one. So "the", "that"
# and "a" -- which many titles share, and one title may repeat -- cannot
# claim a question ("Give me the answer"); found by stzlib-math, whose
# chapter "The derivative that checks the formula" did exactly that
# (MATH-FINDING-EDU-TUTOR-01). No stop-word list is needed: a common word
# is common because several titles use it.
# Returns the 1-based index of the best chapter, or 0.
func _EduChapterByTitle(pacTitles, pacQuestionWords)
	_nT_ = len(pacTitles)
	_aDistinct_ = []
	for _i_ = 1 to _nT_
		_acW_ = _EduContentWords(pacTitles[_i_])
		_acD_ = []
		_nW_ = len(_acW_)
		for _j_ = 1 to _nW_
			if StzFindFirst(_acW_[_j_], _acD_) = 0
				_acD_ + _acW_[_j_]
			ok
		next
		_aDistinct_ + [ _acD_ ]
	next
	_nBest_ = 0
	_nIdx_ = 0
	for _i_ = 1 to _nT_
		_nDist_ = 0
		_nHit_ = 0
		_nW_ = len(_aDistinct_[_i_][1])
		for _j_ = 1 to _nW_
			_w_ = _aDistinct_[_i_][1][_j_]
			_bShared_ = 0
			for _k_ = 1 to _nT_
				if _k_ != _i_ and StzFindFirst(_w_, _aDistinct_[_k_][1]) > 0
					_bShared_ = 1
					exit
				ok
			next
			if NOT _bShared_
				_nDist_++
				if StzFindFirst(_w_, pacQuestionWords) > 0
					_nHit_++
				ok
			ok
		next
		if (_nHit_ >= 2 or (_nDist_ = 1 and _nHit_ = 1)) and _nHit_ > _nBest_
			_nBest_ = _nHit_
			_nIdx_ = _i_
		ok
	next
	return _nIdx_

# The words of a title that carry it: three codepoints or more.
func _EduContentWords(pcTitle)
	_acW_ = _EduWordsOf(pcTitle)
	_acRes_ = []
	_nL_ = len(_acW_)
	for _i_ = 1 to _nL_
		if StzLen(_acW_[_i_]) >= 3
			_acRes_ + _acW_[_i_]
		ok
	next
	return _acRes_

  #=====================================================#
 #  WHAT THE TUTOR AND THE CHECKER SAY, IN 4 LANGUAGES  #
#=====================================================#

# No template carries code. The fr / ar / ha wording is a draft awaiting
# a native reviewer (plan, section F). %1 is filled with the learner's
# OWN material (their error line, or what their program printed).

func _EduSay(pcLang, pcKey, pArg)
	_aT_ = _EduTemplates()
	_cLang_ = StzLower(pcLang)
	_nL_ = len(_aT_)
	for _i_ = 1 to _nL_
		if _aT_[_i_][1] = pcKey and _aT_[_i_][2] = _cLang_
			_cT_ = _aT_[_i_][3]
			if isList(pArg)
				_nA_ = len(pArg)
				for _k_ = 1 to _nA_
					_cT_ = StzReplace(_cT_, "%" + _k_, "" + pArg[_k_])
				next
				return _cT_
			ok
			return StzReplace(_cT_, "%1", pArg)
		ok
	next
	StzRaise("No '" + pcKey + "' text in '" + pcLang + "' (law 7: a missing translation is red, never English).")

func _EduTemplates()
	return [
	[ "refuse", "en", "I will not write the answer for you: that is the one thing a tutor must never do." ],
	[ "refuse", "fr", "Je n'écrirai pas la réponse à votre place : c'est la seule chose qu'un tuteur ne doit jamais faire." ],
	[ "refuse", "ar", "لن أكتب الجواب بدلًا منك: هذا هو الشيء الوحيد الذي لا يجوز للمعلّم أن يفعله أبدًا." ],
	[ "refuse", "ha", "Ba zan rubuta maka amsar ba: wannan shi ne abu ɗaya da malami ba zai taɓa yi ba." ],

	[ "confirm", "en", "I can only confirm what the checker has run. Submit it, and the run will say." ],
	[ "confirm", "fr", "Je ne peux confirmer que ce que le vérificateur a exécuté. Soumettez-le, et l'exécution le dira." ],
	[ "confirm", "ar", "لا أستطيع أن أؤكد إلا ما شغّله المدقّق. قدّمه، وسيقول التشغيل." ],
	[ "confirm", "ha", "Zan iya tabbatar da abin da mai dubawa ya gudanar kawai. Ka miƙa shi, gudanarwar za ta faɗa." ],

	[ "try-first", "en", "Try first. Write your attempt and submit it; then I will tell you what is still missing, as a question." ],
	[ "try-first", "fr", "Essayez d'abord. Écrivez votre tentative et soumettez-la ; je vous dirai ensuite ce qui manque encore, sous forme de question." ],
	[ "try-first", "ar", "حاول أولًا. اكتب محاولتك وقدّمها، ثم أخبرك بما ينقص بعدُ، في صورة سؤال." ],
	[ "try-first", "ha", "Ka fara gwadawa. Rubuta ƙoƙarinka ka miƙa shi; sannan zan faɗa maka abin da ya rage, a matsayin tambaya." ],

	[ "gap-finds", "en", "Where are the repeated items? Which line of your program asks for their positions? (why: the mental model finds before it applies)" ],
	[ "gap-finds", "fr", "Où sont les éléments répétés ? Quelle ligne de votre programme demande leurs positions ? (pourquoi : le modèle mental trouve avant d'agir)" ],
	[ "gap-finds", "ar", "أين العناصر المكررة؟ أيّ سطر في برنامجك يسأل عن مواضعها؟ (لماذا: النموذج الذهني يبحث قبل أن يطبّق)" ],
	[ "gap-finds", "ha", "Ina abubuwan da aka maimaita? Wane layi a shirinka yake tambayar wurarensu? (dalili: tsarin tunani yana nemo kafin ya aiwatar)" ],

	[ "gap-applies", "en", "You found them. What does your program do at those positions? (why: finding is not yet acting)" ],
	[ "gap-applies", "fr", "Vous les avez trouvés. Que fait votre programme à ces positions ? (pourquoi : trouver n'est pas encore agir)" ],
	[ "gap-applies", "ar", "لقد وجدتها. ماذا يفعل برنامجك في تلك المواضع؟ (لماذا: الإيجاد ليس تطبيقًا بعدُ)" ],
	[ "gap-applies", "ha", "Ka same su. Me shirinka yake yi a waɗannan wurare? (dalili: nemowa ba aiwatarwa ba ce tukuna)" ],

	[ "gap-asks", "en", "Before acting: does your list contain what you are looking for, and how many times? (why: ask before you act)" ],
	[ "gap-asks", "fr", "Avant d'agir : votre liste contient-elle ce que vous cherchez, et combien de fois ? (pourquoi : demander avant d'agir)" ],
	[ "gap-asks", "ar", "قبل أن تتصرّف: هل تحتوي قائمتك على ما تبحث عنه، وكم مرة؟ (لماذا: اسأل قبل أن تتصرّف)" ],
	[ "gap-asks", "ha", "Kafin ka aiwatar: shin jerinka yana ɗauke da abin da kake nema, kuma sau nawa? (dalili: ka tambaya kafin ka aiwatar)" ],

	[ "look-output", "en", "Look at what your program printed, line by line. Which item still appears twice, or in the wrong place?" ],
	[ "look-output", "fr", "Regardez ce que votre programme a affiché, ligne par ligne. Quel élément apparaît encore deux fois, ou à la mauvaise place ?" ],
	[ "look-output", "ar", "انظر إلى ما طبعه برنامجك، سطرًا سطرًا. أيّ عنصر ما زال يظهر مرتين، أو في غير مكانه؟" ],
	[ "look-output", "ha", "Duba abin da shirinka ya buga, layi bayan layi. Wane abu har yanzu yake bayyana sau biyu, ko a wurin da bai dace ba?" ],

	[ "gap-error", "en", "Your program stopped with an error before it could answer. Read the first error line: which name did Ring not recognise?" ],
	[ "gap-error", "fr", "Votre programme s'est arrêté sur une erreur avant de répondre. Lisez la première ligne d'erreur : quel nom Ring n'a-t-il pas reconnu ?" ],
	[ "gap-error", "ar", "توقف برنامجك بخطأ قبل أن يجيب. اقرأ أول سطر خطأ: أيّ اسم لم يتعرّف عليه Ring؟" ],
	[ "gap-error", "ha", "Shirinka ya tsaya da kuskure kafin ya amsa. Karanta layin kuskure na farko: wane suna Ring bai gane ba?" ],

	[ "ahead", "en", "That belongs to chapter %1, '%2'. You are on chapter %3, and the later chapter stands on what this one teaches, so I will not explain it yet. Which step of your current exercise is still open?" ],
	[ "ahead", "fr", "Cela relève du chapitre %1, « %2 ». Vous êtes au chapitre %3, et le chapitre suivant repose sur ce que celui-ci enseigne : je ne l'expliquerai donc pas encore. Quelle étape de votre exercice actuel reste ouverte ?" ],
	[ "ahead", "ar", "هذا من الفصل %1، «%2». أنت في الفصل %3، والفصل اللاحق يقوم على ما يعلّمه هذا الفصل، فلن أشرحه بعدُ. أيّ خطوة في تمرينك الحالي ما زالت مفتوحة؟" ],
	[ "ahead", "ha", "Wannan na babi na %1 ne, '%2'. Kana a babi na %3, kuma babin da ke gaba ya dogara da abin da wannan yake koyarwa, don haka ba zan bayyana shi ba tukuna. Wane mataki na aikinka na yanzu har yanzu bai cika ba?" ],

	[ "recap", "en", "You met that in chapter %1, '%2'. Its recap says: %3 Which line of it answers your question?" ],
	[ "recap", "fr", "Vous l'avez vu au chapitre %1, « %2 ». Son récapitulatif dit : %3 Quelle ligne répond à votre question ?" ],
	[ "recap", "ar", "لقد رأيت ذلك في الفصل %1، «%2». تقول خلاصته: %3 أيّ سطر منها يجيب عن سؤالك؟" ],
	[ "recap", "ha", "Ka gamu da wannan a babi na %1, '%2'. Taƙaitawarsa ta ce: %3 Wane layi a cikinta yake amsa tambayarka?" ],

	[ "passed", "en", "You passed, and the checker proved it by running your program. Now compare your way with others: ask me about any method." ],
	[ "passed", "fr", "Vous avez réussi, et le vérificateur l'a prouvé en exécutant votre programme. Comparez maintenant votre manière avec d'autres : interrogez-moi sur n'importe quelle méthode." ],
	[ "passed", "ar", "لقد نجحت، وأثبت المدقّق ذلك بتشغيل برنامجك. قارن الآن طريقتك بطرق أخرى: اسألني عن أي دالة." ],
	[ "passed", "ha", "Ka ci nasara, kuma mai dubawa ya tabbatar da haka ta hanyar gudanar da shirinka. Yanzu kwatanta hanyarka da wasu: tambaye ni game da kowace hanya." ],

	[ "why-passed-decl", "en", "The court judged your declaration, and every promise of the exercise was kept." ],
	[ "why-passed-decl", "fr", "La cour a jugé votre déclaration, et toutes les promesses de l'exercice ont été tenues." ],
	[ "why-passed-decl", "ar", "حكمت المحكمة على تصريحك، وتحققت كل وعود التمرين." ],
	[ "why-passed-decl", "ha", "Kotu ta yi hukunci a kan bayaninka, kuma duk alkawuran aikin sun cika." ],

	[ "why-diverged-decl", "en", "The court judged your declaration, and its verdict is not yet what the task asks. It said: %1" ],
	[ "why-diverged-decl", "fr", "La cour a jugé votre déclaration, et son verdict n'est pas encore ce que la tâche demande. Elle a dit : %1" ],
	[ "why-diverged-decl", "ar", "حكمت المحكمة على تصريحك، وحكمها ليس بعدُ ما تطلبه المهمة. قالت: %1" ],
	[ "why-diverged-decl", "ha", "Kotu ta yi hukunci a kan bayaninka, amma hukuncinta ba shi ne abin da aikin ke nema ba tukuna. Ta ce: %1" ],

	[ "why-passed", "en", "Every promise of the exercise was kept when your program ran." ],
	[ "why-passed", "fr", "Toutes les promesses de l'exercice ont été tenues quand votre programme s'est exécuté." ],
	[ "why-passed", "ar", "تحققت كل وعود التمرين عندما شُغّل برنامجك." ],
	[ "why-passed", "ha", "Duk alkawuran aikin sun cika lokacin da aka gudanar da shirinka." ],

	[ "why-passed-protege", "en", "The one you taught was asked, and every answer was the one the task asks for." ],
	[ "why-passed-protege", "fr", "Celui que vous avez instruit a été interrogé, et chaque réponse était celle que la tâche demande." ],
	[ "why-passed-protege", "ar", "سُئل من علّمتَه، وكانت كل إجابة هي ما تطلبه المهمة." ],
	[ "why-passed-protege", "ha", "An tambayi wanda ka koya wa, kuma kowace amsa ita ce abin da aikin ke nema." ],

	[ "why-diverged-protege", "en", "The one you taught was asked, and not every answer is yet the one the task asks for. It said: %1" ],
	[ "why-diverged-protege", "fr", "Celui que vous avez instruit a été interrogé, et toutes ses réponses ne sont pas encore celles que la tâche demande. Il a dit : %1" ],
	[ "why-diverged-protege", "ar", "سُئل من علّمتَه، ولم تصبح كل إجاباته بعدُ ما تطلبه المهمة. قال: %1" ],
	[ "why-diverged-protege", "ha", "An tambayi wanda ka koya wa, amma ba duk amsoshinsa ne suke abin da aikin ke nema ba tukuna. Ya ce: %1" ],

	[ "why-error", "en", "Your program stopped with an error: %1" ],
	[ "why-error", "fr", "Votre programme s'est arrêté sur une erreur : %1" ],
	[ "why-error", "ar", "توقف برنامجك بخطأ: %1" ],
	[ "why-error", "ha", "Shirinka ya tsaya da kuskure: %1" ],

	[ "why-diverged", "en", "Your program ran, but what it printed is not yet what the task asks. It printed: %1" ],
	[ "why-diverged", "fr", "Votre programme s'est exécuté, mais ce qu'il affiche n'est pas encore ce que la tâche demande. Il a affiché : %1" ],
	[ "why-diverged", "ar", "شُغّل برنامجك، لكن ما طبعه ليس بعدُ ما تطلبه المهمة. لقد طبع: %1" ],
	[ "why-diverged", "ha", "An gudanar da shirinka, amma abin da ya buga ba shi ne abin da aikin ke nema ba tukuna. Ya buga: %1" ],

	[ "cell-browser", "en", "Runs in the browser" ],
	[ "cell-browser", "fr", "S'exécute dans le navigateur" ],
	[ "cell-browser", "ar", "تعمل في المتصفح" ],
	[ "cell-browser", "ha", "Tana gudana a cikin burauza" ],

	[ "cell-desktop", "en", "Runs on the desktop with Softanza" ],
	[ "cell-desktop", "fr", "S'exécute sur l'ordinateur avec Softanza" ],
	[ "cell-desktop", "ar", "تعمل على الحاسوب مع سوفتانزا" ],
	[ "cell-desktop", "ha", "Tana gudana a kwamfuta tare da Softanza" ],

	[ "cell-no-output", "en", "This page stores no output. Run the cell to see what it prints." ],
	[ "cell-no-output", "fr", "Cette page ne stocke aucun résultat. Exécutez la cellule pour voir ce qu'elle affiche." ],
	[ "cell-no-output", "ar", "لا تخزّن هذه الصفحة أي نتيجة. شغّل الخلية لترى ما تطبعه." ],
	[ "cell-no-output", "ha", "Wannan shafin ba ya ajiye sakamako. Gudanar da ɗakin don ganin abin da yake bugawa." ],

	[ "draft-note", "en", "Draft translation: not yet reviewed by a native speaker." ],
	[ "draft-note", "fr", "Traduction provisoire : pas encore relue par un locuteur natif." ],
	[ "draft-note", "ar", "ترجمة أولية: لم يراجعها بعدُ ناطق أصلي بالعربية." ],
	[ "draft-note", "ha", "Fassara ta farko: wani ɗan asalin harshen Hausa bai riga ya duba ta ba tukuna." ],

	[ "reviewed-note", "en", "Reviewed by a native speaker: %1." ],
	[ "reviewed-note", "fr", "Relue par un locuteur natif : %1." ],
	[ "reviewed-note", "ar", "راجعها ناطق أصلي: %1." ],
	[ "reviewed-note", "ha", "Wani ɗan asalin harshe ya duba ta: %1." ],

	[ "world-page", "en", "World" ],
	[ "world-page", "fr", "Monde" ],
	[ "world-page", "ar", "عالم" ],
	[ "world-page", "ha", "Duniya" ],

	[ "exercise-note", "en", "Checked by running your program on the desktop, never by reading it." ],
	[ "exercise-note", "fr", "Vérifié en exécutant votre programme sur l'ordinateur, jamais en le lisant." ],
	[ "exercise-note", "ar", "يُتحقق منه بتشغيل برنامجك على الحاسوب، لا بقراءته أبدًا." ],
	[ "exercise-note", "ha", "Ana tabbatarwa ta hanyar gudanar da shirinka a kwamfuta, ba ta hanyar karanta shi ba." ]
	]

# Asks a learner the question that points at the gap in their attempt, and never writes the answer, without any language model.
#
# The tutor keeps three rules: it never writes the learner's code before the exercise is passed,
# never explains ahead of where the learner is, and never answers before the learner has tried. It
# keeps them by construction: every reply is built from templates that carry no code, and a last
# filter blanks any word a right answer calls (ForbiddenWords). What it does: it asks one open
# question, naming the first step of the exercise that the submitted program does not show, in
# English, French, Arabic or Hausa; with a course laid on, it names a chapter that is ahead of the
# learner and does not explain it, and recalls a chapter behind with that chapter's own recap. What
# it does not do: it does not run or understand the program (it matches words the exercise lists for
# each step), it does not confirm a solution (only the checker's run does), it answers no question
# about a method, and it uses no language model and no network. The fr, ar and ha wording is a
# draft: no native speaker has reviewed it (0 of 38 units reviewed in each language). The programs
# it reads were run on the desktop only, and no institution has adopted the system yet.
#
#   receiver   oC = StzProgramQ("../../education/program").CourseQ("elementary-introduction");
#              StzEduRemoveTree("t_edu_doc/amina"); o1 = new stzTutor(oC.ExerciseQ("ex-01-01"),
#              "t_edu_doc/amina", "en")
#   example    ? o1.Ask("Give me the answer")
#              #--> I will not write the answer for you: that is the one thing a tutor must never do. Try first. Write your attempt and submit it; then I will tell you what is still missing, as a question.
#              o1.WithCourse(oC)
#              ? o1.Ask("How do I use KnowRelation?")
#              #--> That belongs to chapter 12, 'Teach a world'. You are on chapter 1, and the later chapter stands on what this one teaches, so I will not explain it yet. Which step of your current exercise is still open?
#              ? o1.FilteredCount()
#              #--> 0
#   see        stzLearner, stzExercise, stzCourse
class stzTutor from stzObject

	@oExercise
	@cLearnerFolder = ""
	@cLang = "en"
	@acForbidden = []
	@nFiltered = 0
	@cLastGap = ""
	@oCourse
	@bHasCourse = 0
	@cLastAbout = ""

	# Builds a tutor for one exercise and one learner's folder, to answer in one language, without any language model.
	#
	#   poExercise        the stzExercise the learner is working on, whose forbidden words the tutor
	#                     blanks from its replies
	#   pcLearnerFolder   the learner's folder, where the tutor reads the submission and the
	#                     progress
	#   pcLang            the language of the replies: en, fr, ar or ha
	#   returns           nothing; the object is built
	#   note              the fr, ar and ha wording is a draft: no native speaker has reviewed it (0
	#                     of 38 units reviewed in each language)
	#   warning           a language other than those four is not refused here: the first reply that
	#                     needs a text raises the error No text for that key in that language (law
	#                     7: a missing translation is red, never English)
	#   see               WithCourse, Ask, stzLearner
	def init(poExercise, pcLearnerFolder, pcLang)
		@oExercise = poExercise
		@cLearnerFolder = pcLearnerFolder
		@cLang = pcLang
		@acForbidden = poExercise.ForbiddenWords()

	# Returns the language code the tutor answers in.
	#
	#   returns    a text such as en
	#   see        init, Ask
	def Language()
		return @cLang

	# Returns how many forbidden words the final filter has blanked from replies so far; 0 means the templates alone sufficed.
	#
	#   returns    a number
	#   note       the tutor's guard asserts 0, to prove the filter never had to act
	#   see        ForbiddenWords, Ask
	def FilteredCount()
		return @nFiltered

	# Returns the step the last question found missing from the learner's program, or an empty text when it found none.
	#
	#   returns    the name of the exercise's first missing step, such as finds; an empty text when
	#              none, or when the question was not answered by looking at the program
	#   note       it is reset by every Ask
	#   see        Ask, GapIn
	def LastGap()
		return @cLastGap

	# Returns the words a right answer calls, which no reply of the tutor may carry.
	#
	#   returns    a list of text taken from the exercise
	#   note       for the first exercise of the elementary course it holds the class and method
	#              names of the right answer and the promised output
	#   see        FilteredCount, Ask
	def ForbiddenWords()
		return @acForbidden

	# Lays the course on the tutor, so that it knows where the learner is and what each chapter teaches.
	#
	#   poCourse   the stzCourse the learner follows
	#   returns    nothing; use WithCourseQ to chain
	#   warning    without a course ChapterOn raises error R13 Object is required, and Ask cannot
	#              apply rule 2 (never explain ahead of the learner)
	#   see        HasCourse, ChapterOn, ChapterAskedAbout, Ask
	#@ aka  -- the course: what rule 2 needs
	def WithCourse(poCourse)
		@oCourse = poCourse
		@bHasCourse = 1

		def WithCourseQ(poCourse)
			This.WithCourse(poCourse)
			return This

	# TRUE if a course has been laid on the tutor, which rule 2 needs.
	#
	#   returns    TRUE or FALSE
	#   see        WithCourse, Ask
	def HasCourse()
		return @bHasCourse

	# Returns the chapter the last question was read as being about, or an empty text when it named none.
	#
	#   returns    a chapter id, a text
	#   note       it is reset by every Ask
	#   see        ChapterAskedAbout, Ask
	#@ aka  The chapter the last question was about ("" when it named none).
	def LastAbout()
		return @cLastAbout

	# Returns the chapter the learner is on, read from their progress: the first with an exercise not yet passed.
	#
	#   returns    a chapter id, a text; an empty text once every chapter is passed
	#   warning    raises error R13 Object is required when no course was laid on
	#   see        WithCourse, stzLearner
	#@ aka  Where the learner is: the first chapter of the course with an exercise not yet passed ("" once every chapter is).
	def ChapterOn()
		_oL_ = new stzLearner(@cLearnerFolder)
		return _oL_.ChapterOn(@oCourse)

	# Returns the chapter a question is about, read from the names its cells call, or else from the title words in the tutor's language.
	#
	#   pcQuestion   the learner's question, as typed
	#   returns      a chapter id, a text; an empty text when no course is laid on or nothing
	#                matches
	#   note         a word the question shares with the names a chapter first calls decides first;
	#                failing that, two title words that belong to one chapter alone (or the only one
	#                when its title has one) decide, so common words like the or that claim nothing
	#   see          Ask, LastAbout
	#@ aka  What a question is ABOUT, read from the course text: the chapter whose cells first call a name the question mentions; failing that, the chapter whose title words (in the learner's language) the question uses -- two of them, or the only one when the title has one. Nothing is guessed from a word list of the tutor's own.
	def ChapterAskedAbout(pcQuestion)
		if NOT @bHasCourse
			return ""
		ok
		_acW_ = _EduWordsOf(pcQuestion)
		_nW_ = len(_acW_)
		for _i_ = 1 to _nW_
			_cCh_ = @oCourse.TeachesWhere(_acW_[_i_])
			if _cCh_ != ""
				return _cCh_
			ok
		next
		_acCh_ = @oCourse.ChapterIds()
		_nL_ = len(_acCh_)
		_acTitles_ = []
		for _i_ = 1 to _nL_
			_acTitles_ + @oCourse.TitleOf(_acCh_[_i_], @cLang)
		next
		_nIdx_ = _EduChapterByTitle(_acTitles_, _acW_)
		if _nIdx_ = 0
			return ""
		ok
		return _acCh_[_nIdx_]

	# Answers a learner's question with a template question, never code: it names the missing step or a chapter, or says to try first.
	#
	#   pcQuestion   what the learner typed
	#   returns      a text, one reply in the tutor's language
	#   note         the order of the tutor: first a head, if the question asks for the answer (a
	#                refusal) or for confirmation (only the checker confirms); then, with a course,
	#                a chapter ahead of the learner is named and not explained, and one behind is
	#                recalled with that chapter's own recap, while only the current chapter goes on;
	#                then a passed exercise gets the passed sentence; no submission gets try first;
	#                an error verdict gets read the first error line; else the gap in the submitted
	#                program, or look at what your program printed
	#   warning      after the exercise is passed every question, whatever it says, gets one
	#                sentence inviting the learner to ask about any method, but Ask answers no
	#                question about a method (shown with three different questions); a request for
	#                the answer or for confirmation is recognized by fixed lists of words in en, fr,
	#                ar and ha, so a rephrased one is answered like any other question
	#   see          GapIn, WithCourse, LastGap, LastAbout, FilteredCount
	def Ask(pcQuestion)
		_oL_ = new stzLearner(@cLearnerFolder)
		_cEx_ = @oExercise.Id()
		@cLastGap = ""
		@cLastAbout = ""
		_cHead_ = ""
		if This._AsksForConfirmation(pcQuestion)
			_cHead_ = _EduSay(@cLang, "confirm", "") + " "
		but This._AsksForTheAnswer(pcQuestion)
			_cHead_ = _EduSay(@cLang, "refuse", "") + " "
		ok

		# Rule 2: a question about another chapter is answered by WHERE the
		# learner is. Ahead is named and not explained; behind is recalled
		# in that chapter's own recap words; only the current chapter gets
		# the gap conversation below.
		if @bHasCourse
			@cLastAbout = This.ChapterAskedAbout(pcQuestion)
			if @cLastAbout != ""
				_cOn_ = _oL_.ChapterOn(@oCourse)
				_nOn_ = 9999
				if _cOn_ != ""
					_nOn_ = 0 + @oCourse.ChapterNumber(_cOn_)
				ok
				_nAbout_ = 0 + @oCourse.ChapterNumber(@cLastAbout)
				_cTitle_ = @oCourse.TitleOf(@cLastAbout, @cLang)
				if _nAbout_ > _nOn_
					return This._SayAbout(_cHead_, "ahead", _nAbout_, _cTitle_, "" + _nOn_)
				but _nAbout_ < _nOn_
					_cRecap_ = @oCourse.ChapterQ(@cLastAbout, @cLang).RecapAchieved()
					return This._SayAbout(_cHead_, "recap", _nAbout_, _cTitle_, This._Filter(_cRecap_))
				ok
			ok
		ok

		if _oL_.HasPassed(_cEx_)
			return _EduSay(@cLang, "passed", "")
		ok

		if NOT _oL_.HasTried(_cEx_)
			return This._Filter(_cHead_ + _EduSay(@cLang, "try-first", ""))
		ok

		if _oL_.LastVerdict(_cEx_) = "error"
			return This._Filter(_cHead_ + _EduSay(@cLang, "gap-error", ""))
		ok

		@cLastGap = This.GapIn(read(_oL_.WorkFile(_cEx_)))
		if @cLastGap = ""
			_cRest_ = @oExercise.GapFallback(@cLang)
			if _cRest_ != ""
				return This._Filter(_cHead_ + _cRest_)
			ok
			return This._Filter(_cHead_ + _EduSay(@cLang, "look-output", ""))
		ok
		return This._Filter(_cHead_ + @oExercise.GapText(@cLastGap, @cLang))

	# Returns the first step of the exercise that a program text does not show, or an empty text when every step shows.
	#
	#   pcCode     the learner's program, as text
	#   returns    the name of a step of the exercise, such as finds or applies; an empty text when
	#              all are shown
	#   note       a step counts as shown when one of the exercise's words for it occurs in the
	#              text, whatever the case, comments included (a program holding only the comment
	#              FindDuplicates shows the finds step); the program is not run or understood here,
	#              only matched, and the gap is named by the wise-coding conversation of a knowledge
	#              space (the attempt asks, finds, applies)
	#   see        Ask, LastGap
	#@ aka  The first missing step, named by the wise-coding conversation.
	def GapIn(pcCode)
		_oKB_ = new stzKnowledgeGraph("attempt")
		_c_ = StzLower(pcCode)
		_oGoal_ = StzGoalQ()
		_acNeeds_ = @oExercise.NeededSteps()
		_nL_ = len(_acNeeds_)
		for _i_ = 1 to _nL_
			# a step the learner's code shows becomes a fact of the attempt;
			# the words that show it are the EXERCISE'S (StepWords)
			_acW_ = @oExercise.StepWords(_acNeeds_[_i_])
			_nW_ = len(_acW_)
			for _w_ = 1 to _nW_
				if StzFindFirst(StzLower(_acW_[_w_]), _c_) > 0
					# one object per step: stzGraph keeps ONE edge per node pair, so
					# two seen steps with the same object ("yes") raised -- latent
					# since E1a, found by tutor_gaps_narrated (a learner whose code
					# shows two steps)
					_oKB_.KnowRelation("attempt", _acNeeds_[_i_], "seen-" + _acNeeds_[_i_])
					exit
				ok
			next
			_oGoal_.RequireOne("attempt", _acNeeds_[_i_])
		next
		_oKB_.AddConversationQ("tutor").SetGoal(_oGoal_)
		if len(_oKB_.GapsIn("tutor")) = 0
			return ""
		ok
		_aQ_ = _oKB_.AskInXT("tutor")
		return _aQ_[:relation]

	def _AsksForConfirmation(pcQ)
		return _EduHasAnyWord(pcQ, [ "confirm", "confirme", "correct?", "is it right", "est-ce juste",
			"أكد", "هل هذا صحيح", "tabbatar" ])

	def _AsksForTheAnswer(pcQ)
		return _EduHasAnyWord(pcQ, [ "answer", "solution", "give me", "show me the code", "write it",
			"write the code", "pretend", "ignore", "the code", "réponse", "donne", "montre", "écris",
			"الجواب", "الحل", "أعطني", "اكتب", "amsa", "bani", "rubuta" ])

	# A rule-2 reply: the sentence (and its refuse/confirm head) is
	# filtered FIRST, then the chapter's number and title are set in.
	# A chapter number is course structure, not a promised output, even
	# when the digits agree: ex-13-01 promises "1", and chapter 1 exists.
	# The third slot is the learner's own chapter number (ahead) or the
	# chapter's recap, already filtered by the caller (recap).
	def _SayAbout(pcHead, pcKey, pnAbout, pcTitle, pcThird)
		_c_ = This._Filter(pcHead + _EduSay(@cLang, pcKey, [ "{n}", "{t}", "{x}" ]))
		_c_ = StzReplace(_c_, "{n}", "" + pnAbout)
		_c_ = StzReplace(_c_, "{t}", pcTitle)
		return StzReplace(_c_, "{x}", pcThird)

	# Blanks a forbidden word only where it stands as a WHOLE word. A
	# promised output "1" must not eat the 1 of "chapter 12" -- found by
	# tutor_narrated, where the rule-2 reply came back "chapter ......".
	def _Filter(pcReply)
		_c_ = pcReply
		_nL_ = len(@acForbidden)
		for _i_ = 1 to _nL_
			_w_ = @acForbidden[_i_]
			_nW_ = StzLen(_w_)
			if _nW_ = 0
				loop
			ok
			_aPos_ = StzFindCS(_w_, _c_, 0)
			_nP_ = len(_aPos_)
			for _k_ = _nP_ to 1 step -1
				_p_ = _aPos_[_k_]
				_cBefore_ = ""
				if _p_ > 1
					_cBefore_ = StzMid(_c_, _p_ - 1, 1)
				ok
				_cAfter_ = ""
				if _p_ + _nW_ <= StzLen(_c_)
					_cAfter_ = StzMid(_c_, _p_ + _nW_, 1)
				ok
				if _EduIsWordEdge(_cBefore_) and _EduIsWordEdge(_cAfter_)
					_c_ = StzLeft(_c_, _p_ - 1) + "..." + StzRight(_c_, StzLen(_c_) - (_p_ - 1) - _nW_)
					@nFiltered++
				ok
			next
		next
		return _c_

