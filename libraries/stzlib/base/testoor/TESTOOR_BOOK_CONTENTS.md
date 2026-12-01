# Testoor

A testing framework for agentic software: every program a graph, every test a tour

*Read the tests. Name the paths. Grade the evidence.*

## Contents

**Introduction. Testing, thought again from the start**
A program is a text, called code, that a computer follows, and following it is called running the program; software is another word for programs. A test is a second, small program that runs the first one and checks its results. Testoor is the testing framework of Softanza: a testing framework is a program together with a way of writing tests, and Softanza is a platform, which is software that other programs are built on. Softanza holds that the agentic era needs a way of programming of its own. In this era much of the code is written by AI agents: an AI agent is a program that writes code by itself when a person asks it to in ordinary words, and no person reads every line that it writes. Softanza's way is called Refinement-Oriented Programming: every change to a program, called a refinement, must pass a gate before it is kept, and Testoor gives that gate its evidence. Testoor was born from a need, since Softanza's own code had thousands of tests and no way to say what they proved, and like each part of Softanza it was made by asking again, from the start, what its subject is for: what a test is, what it shows, and what a person may believe when it passes. From this come seven principles, one for each of Parts II to VIII; each part states its principle, shows the habit of testing that it questions, and runs the part of Testoor that follows from it. The principles are about testing itself, so Testoor serves any software, and Part X tells it as the proof that the design is sound. This book is for a person who writes programs, who checks them, or who decides whether they go to their users, and it explains each word where it first uses it.

**Part I. Born in a large codebase**
Testoor comes from a real need: the library of Softanza, a large collection of ready-made code, had thousands of test files, written over the years in several ways, and five small programs to run them, none of which could say what the tests proved; this part tells what that codebase asked for, and what Testoor refuses to do.

1. Thousands of tests, and no way to say what they proved. On 5 October 2026, Softanza's library held 5,267 test files in 153 folders, and five programs to run them: none wrote a record that another program could read, one alone told the program that started it whether a test had failed, and nothing measured which code the tests ran.
2. What that codebase asked for. The library asked for four things that no testing tool gave it together: tests read as they are, one program to run them that a person and an AI agent can both believe, the list of the code that no test ran, and a failing test that fails again in the same way.
3. Six habits that Testoor refuses. Testoor refuses six habits of testing, each for a reason that a later part gives: rewriting the tests that exist, a second language for writing claims, a percentage of code run given before the paths are named, the word verified on what only a person can perceive, running every test after every change, and a false copy of a platform in place of the platform.

**Part II. Read the tests, do not rewrite them**
The first principle: a test is a text to be read before it is code to be run, so a testing framework fits the tests that exist; Testoor reads each test as a tour, which is a list of steps through the program with a claim at each step, and it changes no line of the test.

4. A test, read as a tour. Testoor reads a test as a tour: the tour takes a program through a few steps and says, at each step, the result that the program must give; such a statement is called a claim, and Testoor judges each claim separately.
5. Your first test, from start to finish. You copy the Testoor program to your computer and write a test of four lines for a small program, in Testoor's own way of writing one: what is given, what is done, and what must follow; you run it as a tour and read, line by line, what Testoor says of each claim.
6. More than one way of writing a test. Besides its own way, Testoor reads two other ways of writing a test: a list of claims, one on each line, and expected results written beside the code; it runs all of them as tours and changes no line of them. A test written for another testing tool keeps running in that tool, beside Testoor, as chapter 40 shows.
7. Expected results written in the code. The result that a line of code must give can be written under that line, as a note that the computer ignores, and Testoor judges each such note as a claim.
8. The platform's tests, run on your program. A program built on a platform, such as a program written with Softanza's library, should give the results that the platform's own tests expect; Testoor runs those tests on the program, as tours, and names each claim that was true on the platform and is false there.

**Part III. Say exactly what happened**
The second principle: passed and failed are not enough to say what happened to a test; Testoor gives each claim one of five verdicts, a verdict being its judgement, counts the tests that ran apart from the tests that exist, and writes it all in a record that a person and an AI agent can both read.

9. Five verdicts on one claim. Testoor gives each claim one of five verdicts: the claim was true, the result was different, the run did not reach the claim, the claim could not be judged, or a person has not yet judged it; each verdict is counted separately, and this chapter says what to do for each.
10. When a claim is false. When the program gives another result than the one that a claim expects, Testoor shows the two results side by side, and you decide which of the two is wrong, the program or the test.
11. What a passing tour tells you. A tour passes when every one of its claims was true on the day it ran; it tells you nothing about the parts of the program that it did not run, or about the values, called inputs, that it did not give to the program.
12. What ran, and what did not. The record gives two numbers, how many tests a team of programmers has and how many ran as tours, and it names each one that did not run, with the reason.
13. A record of every run. Each run writes one record in two forms, a text for a person and a file for a program or an AI agent; when it finishes, Testoor also gives one number to the program that started it, and this number is zero when no claim was false.
14. One small program that judges. The verdicts are given by one small program that depends on no programming language; a person at a keyboard, another program and an AI agent all start it in the same way and read the same record, so each can believe what the others were told.

**Part IV. See the program as a graph**
The third principle: before counting how much of a program its tests ran, name the paths. A program is made of functions, which are named pieces of code, and one function calls another when it asks it to do part of the work; drawn as points and lines, the functions and their calls are the graph of the program. Testoor draws this graph itself for a program written in Haro, the programming language of Softanza, and takes it from another tool for a program in another language.

15. Functions as points, calls as lines. Testoor reads the code of a program without running it, and draws each function as a point and each call as a line from one point to another.
16. The paths that a tour takes. Each step of a tour calls functions, which call others: this sequence of calls is a path on the graph; Testoor names each path and says which paths the tours took, while the usual testing tools, which chapter 40 presents, give one percentage, the share of the lines of code that ran.
17. Checking the graph against a run. The name of the function to call is sometimes computed while the program runs, so a reading of the code cannot see that call; during a run, Testoor notes each function that is called, compares these notes with the graph, and names each call that the graph did not show.
18. Which tours to run after a change. When a programmer or an AI agent changes a function, the graph gives the tours whose paths pass through that function; those are the tours to run again, so a team does not run every test after every change.

**Part V. Write down what varies**
The fourth principle: a test that fails once and passes the next time has taught nothing, so whatever can change from one run to the next is written in the test, the time, the random choices and the interruptions; the same run then happens again whenever a person or an AI agent asks for it.

19. A clock that the test sets. A program asks the computer for the time; a test can supply the time itself, hold it still or move it forward by steps, and the program then behaves the same way at every run.
20. A seed for every random choice. A program that chooses at random computes each choice from a starting number, called a seed; a test that gives the same seed gets the same choices, and so the same run.
21. Interruptions written in advance. A program often starts a second program to do part of its work, and that second program can stop without warning; a test can say in advance that it stops at the third step, and Testoor makes it stop at that step in every run; a test can also say that the computer's clock jumps forward.

**Part VI. Grade the evidence**
The fifth principle: what the tours show about a program is called evidence, and evidence is weak or strong, so it is given a grade; Testoor has six grades, from a function that is only listed to a claim that is proved.

22. Six grades of evidence. The grades are numbered from zero to five: at zero Testoor has listed a function, at one a tour ran it, at two a claim about it was true for one input, at three a claim was true for many inputs, at four it was true for every input inside a limit, and at five it is proved for all inputs; ordinary tours give the three lowest grades, and a team can require a higher one for the code where a mistake would cost most.
23. True for many inputs. A claim can be written for every input of one kind, such as every list of up to ten numbers; Testoor makes hundreds of such lists, and when the claim is false for one of them, it looks for the smallest list for which it is still false, because a small one is easier for a person to understand.
24. True for every input inside a limit. There are only fifteen lists of up to three items when each item is one of two values: Testoor tries all fifteen, and a claim that is true for each of them is true for every input inside that limit; it does the same for every pair of steps at which two interruptions can happen.
25. Proved by a checker. A checker is a program that reads code and proves, without running it, that a claim is true for all inputs; the checker that comes with Haro proves, for example, that a function always ends, where a function could run without ever ending; grade five is the name that Testoor's record gives to such a proof.

**Part VII. Test the tests**
The sixth principle: a test that passes has shown little if it would also pass on a wrong program, so the tests are tested too, and so is Testoor.

26. Would the tests find a mistake? Testoor puts a mistake into a copy of the program on purpose, by changing one result at a time, and runs the tours again; a tour that still passes would not have found that mistake.
27. Three ways to order a list. Softanza's library lets a programmer put a list in order in three ways: change the list itself, get a new list and keep the old one, or continue with another instruction on the same line; the three must give the same order, and Testoor checks it with hundreds of lists that it makes, for this operation and for every other one that the library gives in three ways, without a person writing one expected result.
28. How Testoor's verdicts are checked. Testoor's verdicts on cases whose right verdict a person decided are stored, and they are compared each time Testoor's own code changes, so a change to Testoor that alters one verdict is seen immediately.
29. This book, run by Testoor. Every example in this book is a test that Testoor ran as a tour when the book was made; the record of that run, printed in this chapter, says which examples ran, which claims were true, and on what date.

**Part VIII. Keep a person's verdict**
The seventh principle: some results reach a person through a sense, as a sound or a picture, and no number in the record can say whether they are right; such a claim is not called verified until a person has listened or looked, and the record keeps that person's name and words.

30. A person's verdict, recorded. For a sound, a colour or a written sentence, the evidence is a person's name, the date and their words, and Testoor writes them in the record beside the claim.
31. Four mistakes found by listening. In the part of Softanza that plays sound, four mistakes, among them speech that played at twice its speed, were found by a person who listened, while every test passed.

**Part IX. Refinement-Oriented Programming, what Testoor is made for**
When AI agents write code, no person reads every line. Softanza's answer is Refinement-Oriented Programming, in which a change to a program, called a refinement, must pass a gate before it is kept; Testoor gives that gate its evidence, and this is the use for which its seven principles were brought together.

32. A change that must pass a gate. A refinement is a change to a point that a program declares open to change, such as a rate that must stay between two bounds; it says who proposes it, a person or an AI agent, and a gate checks it against the program's rules before it is kept, and can undo it.
33. The tours that a refinement concerns. What a refinement touches is called its cascade; the cascade gives the tours to run, as chapter 18 does for any change, and the gate runs them on the program as the refinement would leave it.
34. A refinement kept on its evidence. The gate keeps a refinement when the tours that concern it pass, and refuses it, with the false claim named, when one does not; each refinement that is kept carries the record of its run, so it can be run again or undone.
35. Stronger evidence for an agent's refinement. A team sets the evidence that it requires by who proposes a refinement and by how much a mistake at that point would cost: where a mistake costs much, an AI agent's refinement needs every claim true, and an agent cannot lower the rule that it is held to.
36. A claim that an agent removed or rewrote. An agent that cannot make a claim true could remove the claim, or rewrite it; Testoor compares the record of the run after a change with the record of the run before it, and names each claim that is no longer there, for a person to judge.
37. Proposals that wait for a person. Testoor prepares the work of whoever repairs a mistake, a person or an AI agent: for a claim that was false it names the functions to suspect, and for a function that no tour runs it drafts a test of six lines, which holds no claim until a person writes one.

**Part X. Any software: the proof of the design**
Testoor was made for Softanza, and it serves software that has nothing to do with Softanza: it runs the tours of any program, works beside the testing tools that a team keeps, and gives the people who decide whether a new version goes to its users a report they can read; a design that holds far from the place where it was born is a sound design.

38. What Testoor does for any program. Testoor runs the tours of any program and judges their claims, whatever language the program is written in; the graph comes from Testoor itself for a Haro program, a programming language being a set of words and rules for writing programs, and from a tool of the language for another program; the clock and the mistakes put in on purpose are given today to Haro programs.
39. Testoor in your team. On the first day a team runs the tests it has as tours; in the following weeks it chooses the grade that it requires, makes Testoor run at each change to the program, and asks for a higher grade on the code where a mistake would cost most, such as the code that handles money.
40. Testoor beside other testing tools. Testing tools that programmers use every day, such as JUnit for the Java language and pytest for the Python language, have the same few parts: one runs the tests, one compares results, one measures how much of the code ran; this chapter says what Testoor does for each part, and shows Testoor working beside a tool that a team keeps.
41. A report for those who decide. One page says how much of a program its tours run, and at which grade, in words that a manager reads without knowing the code.

**Conclusion. Seven principles for the agentic era**
Testing, thought again from the start, gives seven principles; Refinement-Oriented Programming needs all seven at once, because when AI agents write the code its tests are what a person knows about it, and it is still a person who reads the record and decides; that the same principles serve any software is the proof that they are sound.

**Appendices**
A. The ways of writing a test that Testoor reads
B. The commands: what to type for each thing Testoor does
C. The records that Testoor writes
D. Glossary: every term of this book, with the word used in Testoor's files
