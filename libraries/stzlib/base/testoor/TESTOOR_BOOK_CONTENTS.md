# Testoor

Testing for Refinement-Oriented Programming, Softanza's paradigm for the agentic era: every program a graph, every test a tour

*Read the tests. Name the paths. Grade the evidence.*

## Contents

**Introduction. Testing in the agentic era**
This book is about testing software at a time when AI agents write much of it. A program is a text, called code, that a computer follows, and following it is called running the program; software is another word for programs. A test is a second, small program that runs the first one and checks its results. An AI agent is a program that writes code by itself when a person asks it to in ordinary words; AI stands for artificial intelligence, and the time in which such agents write much of the code is called the agentic era. No person can read every line that agents write. Softanza, a platform, which is software that other programs are built on, answers with a paradigm, which means a way of programming, called Refinement-Oriented Programming: every change to a program is a refinement, and a refinement must pass a gate, which is a check made by a program, before it is kept. A gate needs evidence that the program still works, and that evidence comes from tests. Testoor is Softanza's testing framework: a program that runs tests, with the rules for writing them and for reading their results. It was made for that gate, and it was made by asking again, from the start, what a test is, what it shows, and what a person may believe when it passes; the answers are seven principles, one for each of Parts II to VIII. Testoor reads each test as a tour, which is a list of steps through the program with a claim at each step, and it sees each program as a graph, which is a drawing of dots joined by lines. Because the principles are about testing itself, Testoor also serves software that has nothing to do with Softanza, and Part X shows it. This book is for a person who writes programs, who checks them, or who decides whether they go to their users, and it explains each word where it first uses it.

**Part I. Refinement-Oriented Programming, and the evidence it needs**
Softanza's answer to the agentic era is a paradigm in which no change enters a program without passing a gate; this part says why the era needs it, what a refinement and its gate are, why the gate needs tests, and how Softanza came to need Testoor for its own code first.

1. Why the agentic era needs another way of programming. An AI agent can propose a thousand changes in an hour, and no person can read a thousand changes; a way of programming made for this era cannot depend on a person reading each one.
2. A refinement, and the gate it must pass. A program marks some of its values as open to change, such as the rate of a tax, which must stay between two limits; a refinement is a change to such a value, it says who proposes it, a person or an AI agent, and a gate checks it against the rules written for that value before it is kept, and can undo it.
3. Why a gate needs tests. A change can respect every rule written for a value and still break the program, because no rule runs the program; only its tests do, so the gate needs what the tests show, and giving the gate that evidence is what Testoor is made for.
4. Softanza needed it first for its own code. On 5 October 2026, the library of Softanza, a large collection of ready-made code, held 5,267 test files in 153 folders and five programs to run them; its programmers needed four things that no testing tool gave them together: tests read as they are, one program to run them that a person and an AI agent can both believe, the list of the code that no test ran, and a failing test that fails again in the same way.
5. Six habits that Testoor sets aside. Testoor sets aside six habits of testing, and Parts II to VIII give the reason for each: rewriting the tests that exist, bringing one more way of writing them, giving one percentage in place of the list of what the tests ran, saying verified of what only a person can see or hear, running every test after every change, and testing against a false copy of a platform, which is a small program that only pretends to be the platform.

**Part II. Read the tests, do not rewrite them**
The first principle: a test is a text to be read before it is code to be run, so a testing framework fits the tests that exist; Testoor reads each test as a tour and changes no line of it, and for the gate this means that the tests a project already has are evidence from the first day.

6. A test, read as a tour. Testoor reads a test as a tour: a tour takes a program through a few steps and says, at each step, the result that the program must give; such a statement is called a claim, and Testoor judges each claim separately.
7. Your first test, from start to finish. You copy the Testoor program to your computer and write a test of four lines for a small program, in the way that Softanza's library writes most of its tests: what is given, what is done, and what must follow; Testoor runs it as a tour, and you read, line by line, what it says of each claim.
8. Three ways of writing a test, all read. Softanza's library writes its tests in three ways: the way of chapter 7, a list of claims with one claim on each line, and expected results written beside the code; Testoor reads all three as tours and brings no way of its own. A test written for another testing tool keeps running in that tool, beside Testoor, as Part X shows.
9. Expected results written in the code. The result that a line of code must give can be written under that line, as a note that the computer ignores, and Testoor judges each such note as a claim.
10. The platform's tests, run on your program. A program built on a platform, such as a program written with Softanza's library, should give the results that the platform's own tests expect; Testoor runs those tests on the program itself, as tours, and names each claim that was true on the platform and is false there, so nothing is tested against a false copy of the platform.

**Part III. Say exactly what happened**
The second principle: passed and failed are not enough to say what happened; Testoor gives each claim one of five verdicts, a verdict being its judgement, and writes a record of every run; a gate can act only on a record that says exactly what happened.

11. Five verdicts on one claim. Testoor gives each claim one of five verdicts: the claim was true, the result was different, the run did not reach the claim, the claim could not be judged, or a person has not yet judged it; each verdict is counted separately, and this chapter says what to do for each.
12. When a claim is false. When the program gives another result than the one that a claim expects, Testoor shows the two results side by side, and you decide which of the two is wrong, the program or the test.
13. What a passing tour tells you. A tour passes when every one of its claims was true on the day it ran; it tells you nothing about the parts of the program that it did not run, or about the values, called inputs, that it did not give to the program.
14. What ran, and what did not. The record gives two numbers, how many tours a team of programmers has and how many ran, and it names each tour that did not run, with the reason.
15. A record of every run. Each run writes one record in two forms, a text for a person and a file for a program or an AI agent; when it finishes, Testoor also gives one number to the program that started it, and this number is zero when no claim was false.
16. One small program that judges. The verdicts are given by one small program that depends on no programming language, a programming language being the set of words and rules in which a program is written; a person at a keyboard, another program and an AI agent all start it in the same way and read the same record, so each can believe what the others were told.

**Part IV. See the program as a graph**
The third principle: before counting how much of a program its tours ran, name the paths. A program is made of functions, which are named pieces of code, and one function calls another when it asks it to do part of the work; drawn as dots joined by lines, the functions and their calls are the graph of the program, and the graph is how the gate knows which tours a refinement concerns. Testoor draws the graph itself for a program written in Haro, the programming language of Softanza, and takes it from a tool made for the language for any other program.

17. Functions as dots, calls as lines. Testoor reads the code of a program without running it, and draws each function as a dot and each call as a line from one dot to another.
18. The paths that a tour takes. Each step of a tour calls functions, which call others: this sequence of calls is a path on the graph; Testoor names each path and says which paths the tours took, while most testing tools give one percentage, the share of the lines of code that ran.
19. Checking the graph against a run. The name of the function to call is sometimes computed while the program runs, so a reading of the code cannot see that call; during a run, Testoor notes each function that is called, compares these notes with the graph, and names each call that the graph did not show.
20. Which tours to run after a change. When a programmer or an AI agent changes a function, the graph gives the tours whose paths pass through that function; those are the tours to run again, so a team does not run every tour after every change.

**Part V. Write down what changes between two runs**
The fourth principle: a tour that fails once and passes the next time has taught nothing, so whatever can change from one run to the next is written in the test, the time, the random choices and the interruptions; the same run then happens again whenever it is asked for, and a gate can run its evidence a second time.

21. A clock that the test sets. A program asks the computer for the time; a test can supply the time itself, hold it still or move it forward by steps, and the program then behaves the same way at every run.
22. A seed for every random choice. A program that chooses at random computes each choice from a starting number, called a seed; a test that gives the same seed gets the same choices, and so the same run.
23. Interruptions written in advance. A program often starts a second program to do part of its work, and that second program can stop without warning; a test can say in advance that it stops at the third step, and Testoor makes it stop at that step in every run; a test can also say that the computer's clock jumps forward.

**Part VI. Grade the evidence**
The fifth principle: what the tours show about a program is called evidence, and evidence is weak or strong, so it is given a grade; Testoor has six grades, from a function that is only listed to a claim that is proved, and a gate can then ask for stronger evidence where a mistake would cost more.

24. Six grades of evidence. The grades are numbered from zero to five: at zero Testoor has listed a function, at one a tour ran it, at two a claim about it was true for one input, at three a claim was true for many inputs, at four it was true for every input inside a limit, and at five it is proved for all inputs; ordinary tours give the three lowest grades, and a team can require a higher one for the code where a mistake would cost most.
25. True for many inputs. A claim can be written for every input of one kind, such as every list of up to ten numbers; Testoor makes hundreds of such lists, and when the claim is false for one of them, it looks for the smallest list for which it is still false, because a small one is easier for a person to understand.
26. True for every input inside a limit. There are only fifteen lists of up to three items, counting the empty list, when each item is one of two values: Testoor tries all fifteen, and a claim that is true for each of them is true for every input inside that limit; it does the same for every pair of steps at which two interruptions can happen.
27. Proved by a checker. A checker is a program that reads code and proves, without running it, that a claim is true for all inputs; the checker that comes with Haro proves, for example, that a function always ends, where a function could run without ever ending; grade five is the name that Testoor's record gives to such a proof.

**Part VII. Test the tests**
The sixth principle: a test that passes has shown little if it would also pass on a wrong program, so the tests are tested too, and so is Testoor; a gate is worth no more than the tests behind it.

28. Would the tours find a mistake? Testoor puts a mistake into a copy of the program on purpose, by changing one result at a time, and runs the tours again; a tour that still passes would not have found that mistake.
29. A check that needs no expected result. To sort a list is to put its items in order, and Softanza's library gives three ways to sort one: change the list itself, get a new list and keep the old one, or sort it in the middle of a longer instruction; the three must give the same order, so Testoor checks it with hundreds of lists that it makes, and no person has to write one expected result; the same check covers every operation that the library gives in three ways.
30. How Testoor's verdicts are checked. Testoor's verdicts on tests whose right verdict a person decided are stored, and they are compared each time Testoor's own code changes, so a change to Testoor that alters one verdict is seen immediately.
31. This book, run by Testoor. Every example in this book is a test that Testoor ran as a tour when the book was made; the record of that run, printed in this chapter, says which examples ran, which claims were true, and on what date.

**Part VIII. Keep a person's verdict**
The seventh principle: some results reach a person through a sense, as a sound or a picture, and no number in the record can say whether they are right; such a claim is not called verified until a person has listened or looked, and the record keeps that person's name and words.

32. A person's verdict, recorded. For a sound, a colour or a written sentence, the evidence is a person's name, the date and their words, and Testoor writes them in the record beside the claim.
33. Four mistakes found by listening. In the part of Softanza that plays sound, four mistakes, among them speech that played at twice its speed, were found by a person who listened, while every test passed.

**Part IX. Testoor at the gate**
This part returns to the gate of Part I with the principles in hand: for each refinement, Testoor finds the tours that it concerns, runs them on the program as the refinement would leave it, and gives the gate a record on which the refinement is kept or refused.

34. The tours that a refinement concerns. The code that a refinement touches is called its cascade; from the cascade, the graph gives the tours to run, as chapter 20 shows for any change, and the gate runs them on the program as the refinement would leave it.
35. A refinement kept on its evidence. The gate keeps a refinement when the tours that concern it pass, and refuses it, with the false claim named, when one does not; each refinement that is kept carries the record of its run and the seed of that run, so the same evidence can be run again and the refinement can be undone.
36. Stronger evidence for an agent's refinement. A team sets the evidence that it requires by who proposes a refinement and by how much a mistake in that value would cost: where a mistake would cost much, an AI agent's refinement needs every claim true, a claim that could not be judged stops it, and an agent cannot weaken the rule that applies to it.
37. Several options, one result. When a program offers several options for one task, such as three ways to sort, the gate runs the same tours on each option and names an option whose results differ from the others.
38. A claim that an agent removed or rewrote. An agent that cannot make a claim true could remove the claim, or rewrite it; Testoor compares the record of the run after a change with the record of the run before it, and names each claim that is no longer there, for a person to judge.
39. What Testoor proposes, and a person decides. Testoor prepares the work of whoever repairs a mistake, a person or an AI agent: for a claim that was false it names the functions to suspect, and for a function that no tour runs it drafts a test of six lines, which holds no claim until a person writes one.

**Part X. Any software: the proof that the principles are sound**
Testoor was made for Softanza, and it also serves software that has nothing to do with Softanza; a framework that works far from the code it was made for rests on sound principles, and this part shows it on a program written in another language.

40. A program in Python, tested by Testoor. A program of two functions written in Python, a programming language that owes nothing to Softanza, is tested by Testoor with four claims: three are true, and the fourth is never reached, because the program fails on an empty list; Testoor names the claim that was not reached and gives the number 1.
41. What Testoor does for any program. For any program, Testoor runs the tours, judges the claims and writes the record; the graph comes from Testoor itself for a Haro program and from a tool made for the language for another program; the clock and the mistakes put in on purpose are given today to Haro programs.
42. Testoor in your team. On the first day a team runs the tests it has as tours; in the following weeks it chooses the grade that it requires, makes Testoor run at each change to the program, and asks for a higher grade on the code where a mistake would cost most, such as the code that handles money.
43. Testoor beside other testing tools. Testing tools that programmers use every day, such as JUnit for the Java language and pytest for the Python language, have the same few parts: one runs the tests, one compares results, one measures how much of the code ran; this chapter says what Testoor does for each part, and shows Testoor working beside a tool that a team keeps.
44. A report for those who decide. One page says how much of a program its tours run, and at which grade, in words that a manager reads without knowing the code.

**Conclusion. Seven principles for the agentic era**
Testing, thought again from the start, gives seven principles, and Refinement-Oriented Programming rests on them: when AI agents write the code, the tours are what a person knows about it, the gate acts on their record, and it is still a person who reads the record and decides. That the same principles serve any software is the proof that they are sound.

**Appendices**
A. The ways of writing a test that Testoor reads
B. The commands: what to type for each thing Testoor does
C. The records that Testoor writes
D. Glossary: every term of this book, with the word used in Testoor's files
